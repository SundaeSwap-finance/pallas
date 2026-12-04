//! Native dispatch regressions. Captures are immutable; mutations are synthetic.
use super::*;
use crate::utils::DijkstraProtParams;
use pallas_addresses::{Network, ShelleyAddress, ShelleyDelegationPart, ShelleyPaymentPart};
use pallas_codec::{minicbor, utils::MaybeIndefArray};
use pallas_crypto::{hash::Hasher, key::ed25519::SecretKey};
use pallas_primitives::{conway, dijkstra as native};
use pallas_traverse::{MultiEraBlock, MultiEraInput, MultiEraOutput};

fn read(name: &str) -> Vec<u8> {
    hex::decode(
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../test_data/musashi-phase1")
                .join(name),
        )
        .unwrap()
        .trim(),
    )
    .unwrap()
}
pub(super) fn params() -> DijkstraProtParams {
    let p: serde_json::Value = serde_json::from_str(include_str!(
        "../../../test_data/musashi-phase1/historical-parameters.json"
    ))
    .unwrap();
    let int = |key: &str| match &p[key] {
        serde_json::Value::String(x) => x.parse::<u64>().unwrap(),
        x => x.as_u64().unwrap(),
    };
    let ratio = |numerator, denominator| conway::RationalNumber {
        numerator,
        denominator,
    };
    let units = |mem: &str, steps: &str| conway::ExUnits {
        mem: int(mem),
        steps: int(steps),
    };
    DijkstraProtParams {
        system_start: "2026-09-07T00:00:00Z".parse().unwrap(),
        epoch_length: 21600,
        slot_length: 1,
        minfee_a: int("min_fee_a") as u32,
        minfee_b: int("min_fee_b") as u32,
        max_block_body_size: int("max_block_size") as u32,
        max_transaction_size: int("max_tx_size") as u32,
        max_block_header_size: int("max_block_header_size") as u32,
        key_deposit: int("key_deposit"),
        pool_deposit: int("pool_deposit"),
        desired_number_of_stake_pools: int("n_opt") as u32,
        protocol_version: (int("protocol_major_ver"), int("protocol_minor_ver")),
        min_pool_cost: int("min_pool_cost"),
        ada_per_utxo_byte: int("coins_per_utxo_size"),
        cost_models_for_script_languages: native::CostModels {
            plutus_v1: None,
            plutus_v2: None,
            plutus_v3: None,
            plutus_v4: None,
            unknown: Default::default(),
        },
        execution_costs: pallas_primitives::ExUnitPrices {
            mem_price: ratio(577, 10_000),
            step_price: ratio(721, 10_000_000),
        },
        max_tx_ex_units: units("max_tx_ex_mem", "max_tx_ex_steps"),
        max_block_ex_units: units("max_block_ex_mem", "max_block_ex_steps"),
        max_value_size: int("max_val_size") as u32,
        collateral_percentage: int("collateral_percent") as u32,
        max_collateral_inputs: int("max_collateral_inputs") as u32,
        expansion_rate: ratio(3, 1000),
        treasury_growth_rate: ratio(1, 5),
        maximum_epoch: int("e_max"),
        pool_pledge_influence: ratio(3, 10),
        pool_voting_thresholds: conway::PoolVotingThresholds {
            motion_no_confidence: ratio(51, 100),
            committee_normal: ratio(51, 100),
            committee_no_confidence: ratio(51, 100),
            hard_fork_initiation: ratio(51, 100),
            security_voting_threshold: ratio(51, 100),
        },
        drep_voting_thresholds: conway::DRepVotingThresholds {
            motion_no_confidence: ratio(67, 100),
            committee_normal: ratio(67, 100),
            committee_no_confidence: ratio(3, 5),
            update_constitution: ratio(3, 4),
            hard_fork_initiation: ratio(3, 5),
            pp_network_group: ratio(67, 100),
            pp_economic_group: ratio(67, 100),
            pp_technical_group: ratio(67, 100),
            pp_governance_group: ratio(3, 4),
            treasury_withdrawal: ratio(67, 100),
        },
        min_committee_size: int("committee_min_size"),
        committee_term_limit: int("committee_max_term_length"),
        governance_action_validity_period: int("gov_action_lifetime"),
        governance_action_deposit: int("gov_action_deposit"),
        drep_deposit: int("drep_deposit"),
        drep_inactivity_period: int("drep_activity"),
        minfee_refscript_cost_per_byte: ratio(15, 1),
        max_ref_script_size_per_block: 1_048_576,
        max_ref_script_size_per_tx: 204_800,
        ref_script_cost_stride: 25_600,
        ref_script_cost_multiplier: ratio(6, 5),
        max_pledge_leverage: None,
        min_pool_margin: ratio(3, 200),
        leios_announcement_period_length: 1_000,
        leios_vote_period_length: 4_000,
        leios_diffusion_period_length: 7_000,
        leios_committee_size: 900,
        leios_quorum_stake_threshold: ratio(3, 4),
        max_endorser_block_references_size: 100_000,
        max_endorser_block_txs_size: 1_000_000,
        max_endorser_block_ex_units: conway::ExUnits {
            mem: 310_000_000,
            steps: 100_000_000_000,
        },
        max_ref_script_size_per_endorser_block: 4_000_000,
        peras_min_candidate_block_age: 0,
        peras_healing_factor: ratio(1, 1),
        peras_cert_boost: 0,
        peras_target_committee_size: 0,
        peras_bootstrap_round: None,
        peras_quorum_threshold_safety_margin: ratio(0, 1),
        ref_inputs_cost_per_multi_asset_policy: 0,
        ref_inputs_cost_per_datum_byte: 0,
    }
}
pub(super) fn env() -> Environment {
    Environment {
        prot_params: MultiEraProtocolParameters::Dijkstra(params()),
        prot_magic: 164,
        block_slot: 1400007,
        network_id: 0,
        acnt: None,
    }
}
fn dispatch(
    tx: &native::BlockTransaction<'_>,
    output: &MultiEraOutput<'_>,
    env: &Environment,
) -> crate::utils::ValidationResult {
    let input = tx.transaction_body.inputs[0].clone();
    let utxos = [(
        MultiEraInput::AlonzoCompatible(Box::new(std::borrow::Cow::Owned(input.into()))),
        output.clone(),
    )]
    .into_iter()
    .collect();
    validate_txs(
        &[MultiEraTx::from_dijkstra(tx)],
        env,
        &utxos,
        &mut CertState::default(),
    )
}
fn captured(test: impl FnOnce(native::BlockTransaction<'_>, MultiEraOutput<'_>)) {
    let raw = read("control.mempool.hex");
    let tx = MultiEraTx::decode_for_era(Era::Dijkstra, &raw).unwrap();
    let input = read("control.input.hex");
    let output = MultiEraOutput::decode(Era::Dijkstra, &input).unwrap();
    assert_eq!(output.era(), Era::Dijkstra);
    test(tx.as_dijkstra().unwrap().clone(), output);
}
pub(super) fn error(result: crate::utils::ValidationResult, expected: &str) {
    assert_eq!(format!("{:?}", result.unwrap_err()), expected);
}

/// A value of `coin` and no assets.
pub(super) fn coin_value(coin: u64) -> native::Value {
    conway::Value::Coin(coin).try_into().unwrap()
}

/// A redeemer budget of `mem` and `steps`.
pub(super) fn declared(mem: u64, steps: u64) -> native::ExUnits {
    pallas_primitives::ExUnits { mem, steps }
        .try_into()
        .unwrap()
}

#[test]
fn dijkstra_captured_control_passes_native_dispatch() {
    captured(|tx, output| {
        assert_eq!(
            MultiEraTx::from_dijkstra(&tx).hash().to_string(),
            "f4ed3784097149431498b0df6ceaf13b3a531df88838d1f8f39df1269eb54b20"
        );
        assert!(
            dispatch(&tx, &output, &env()).is_ok(),
            "{:?}",
            dispatch(&tx, &output, &env())
        );
        let block_raw = read("control.block.hex");
        let block_tx: native::BlockTransaction = minicbor::decode(&block_raw).unwrap();
        assert!(block_tx.success);
        assert_eq!(
            block_tx.transaction_body.raw_cbor(),
            tx.transaction_body.raw_cbor()
        );
        assert_eq!(
            block_tx.transaction_witness_set.raw_cbor(),
            tx.transaction_witness_set.raw_cbor()
        );
        assert!(dispatch(&block_tx, &output, &env()).is_ok());
        // Accepted alternate mempool wrapper is synthetic; bytes inside are unchanged.
        let mut alternate = vec![0x84];
        alternate.extend(tx.transaction_body.raw_cbor());
        alternate.extend(tx.transaction_witness_set.raw_cbor());
        alternate.extend([0xf5, 0xf6]);
        let decoded = MultiEraTx::decode_for_era(Era::Dijkstra, &alternate).unwrap();
        assert!(dispatch(decoded.as_dijkstra().unwrap(), &output, &env()).is_ok());
    });
}
#[test]
fn dijkstra_captured_signatures_are_required_and_all_verified() {
    captured(|mut tx, output| {
        let original = tx.transaction_witness_set.clone();
        tx.transaction_witness_set.vkeywitness = None;
        error(
            dispatch(&tx, &output, &env()),
            "PostAlonzo(VKWitnessMissing)",
        );
        tx.transaction_witness_set = original.clone();
        let mut witness = original.vkeywitness.as_ref().unwrap()[0].clone();
        witness.signature = vec![0; 64].into();
        tx.transaction_witness_set.vkeywitness =
            native::NonEmptySet::from_vec(vec![witness.clone()]);
        error(
            dispatch(&tx, &output, &env()),
            "PostAlonzo(VKWrongSignature)",
        );
        // A valid required witness cannot hide an invalid additional witness.
        tx.transaction_witness_set.vkeywitness = native::NonEmptySet::from_vec(vec![
            original.vkeywitness.as_ref().unwrap()[0].clone(),
            witness.clone(),
        ]);
        error(
            dispatch(&tx, &output, &env()),
            "PostAlonzo(VKWrongSignature)",
        );
        witness.vkey = vec![0; 31].into();
        tx.transaction_witness_set.vkeywitness = native::NonEmptySet::from_vec(vec![witness]);
        error(
            dispatch(&tx, &output, &env()),
            "DijkstraMalformed(\"key witness\")",
        );
    });
}

// Re-sign synthetic body changes with a public deterministic test key, and make
// a synthetic key-locked UTxO with the original coin. Never overwrite captures.
pub(super) fn synthetic(
    test: impl FnOnce(native::BlockTransaction<'_>, native::TransactionOutput<'_>),
) {
    captured(|mut tx, output| {
        let key = SecretKey::from([71; 32]);
        let address = ShelleyAddress::new(
            Network::Testnet,
            ShelleyPaymentPart::Key(Hasher::<224>::hash(key.public_key().as_ref())),
            ShelleyDelegationPart::Null,
        )
        .to_vec();
        tx.transaction_body.outputs =
            MaybeIndefArray::Def(vec![native::TransactionOutput::PostAlonzo(
                native::PostAlonzoTransactionOutput {
                    address: address.clone().into(),
                    value: coin_value(output.value().coin() - tx.transaction_body.fee),
                    datum_option: None,
                    script_ref: None,
                }
                .into(),
            )]);
        let input = native::TransactionOutput::PostAlonzo(
            native::PostAlonzoTransactionOutput {
                address: address.into(),
                value: coin_value(output.value().coin()),
                datum_option: None,
                script_ref: None,
            }
            .into(),
        );
        sign(&mut tx);
        test(tx, input);
    });
}
pub(super) fn sign(tx: &mut native::BlockTransaction<'_>) {
    let key = SecretKey::from([71; 32]);
    let hash = Hasher::<256>::hash(&minicbor::to_vec(&tx.transaction_body).unwrap());
    tx.transaction_witness_set.vkeywitness =
        native::NonEmptySet::from_vec(vec![native::VKeyWitness {
            vkey: key.public_key().as_ref().to_vec().into(),
            signature: key.sign(hash).as_ref().to_vec().into(),
        }]);
}
#[test]
fn dijkstra_validity_is_half_open() {
    synthetic(|mut tx, input| {
        tx.transaction_body.validity_interval_start = Some(1400000);
        tx.transaction_body.ttl = Some(1400010);
        sign(&mut tx);
        let output = MultiEraOutput::from_dijkstra(&input);
        for slot in [1400000, 1400007, 1400009] {
            let mut e = env();
            e.block_slot = slot;
            assert!(dispatch(&tx, &output, &e).is_ok());
        }
        let mut e = env();
        e.block_slot = 1399999;
        error(
            dispatch(&tx, &output, &e),
            "PostAlonzo(BlockPrecedesValInt)",
        );
        for slot in [1400010, 1400011] {
            e.block_slot = slot;
            error(dispatch(&tx, &output, &e), "PostAlonzo(BlockExceedsValInt)");
        }
    });
}
#[test]
fn dijkstra_pool_metadata_hash_is_at_most_32_bytes() {
    synthetic(|mut tx, input| {
        let operator = Hasher::<224>::hash(SecretKey::from([71; 32]).public_key().as_ref());
        let mut account = vec![0xe0];
        account.extend(operator.as_ref());
        let mut e = env();
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.pool_deposit = 0;
        let cost = pp.min_pool_cost;
        let output = MultiEraOutput::from_dijkstra(&input);
        for (size, expected) in [
            (32, None),
            (
                33,
                Some("DijkstraInvalidCertificate(\"pool metadata hash too big\")"),
            ),
        ] {
            let metadata = native::PoolMetadata {
                url: "https://pool.example".into(),
                hash: vec![7; size].into(),
            };
            tx.transaction_body.certificates =
                native::NonEmptySet::from_vec(vec![native::Certificate::PoolRegistration {
                    operator,
                    vrf_keyhash: [9; 32].into(),
                    bls_key: None,
                    pledge: 0,
                    cost,
                    margin: native::RationalNumber {
                        numerator: 0,
                        denominator: 1,
                    }
                    .try_into()
                    .unwrap(),
                    reward_account: account.clone().into(),
                    pool_owners: vec![].into(),
                    relays: vec![].try_into().unwrap(),
                    pool_metadata: Some(metadata),
                }]);
            sign(&mut tx);
            let result = dispatch(&tx, &output, &e);
            match expected {
                None => assert!(result.is_ok(), "{result:?}"),
                Some(expected) => error(result, expected),
            }
        }
    });
}
#[test]
fn dijkstra_collateral_without_redeemers_meets_only_the_rules_that_always_hold() {
    synthetic(|mut tx, input| {
        let collateral = native::TransactionInput::new([12; 32].into(), 0);
        let unsigned = native::TransactionInput::new([13; 32].into(), 0);
        let missing = native::TransactionInput::new([14; 32].into(), 0);
        fn at<'x>(
            payment: ShelleyPaymentPart,
            delegation: ShelleyDelegationPart,
            coin: u64,
        ) -> native::TransactionOutput<'x> {
            native::TransactionOutput::PostAlonzo(
                native::PostAlonzoTransactionOutput {
                    address: ShelleyAddress::new(Network::Testnet, payment, delegation)
                        .to_vec()
                        .into(),
                    value: coin_value(coin),
                    datum_option: None,
                    script_ref: None,
                }
                .into(),
            )
        }
        let coin = MultiEraOutput::from_dijkstra(&input).value().coin();
        let other_key = at(
            ShelleyPaymentPart::Key([0; 28].into()),
            ShelleyDelegationPart::Null,
            coin,
        );
        let spent = tx.transaction_body.inputs[0].clone();
        let output = MultiEraOutput::from_dijkstra(&input);
        let utxos = [
            (spent, output.clone()),
            (collateral.clone(), output.clone()),
            (unsigned.clone(), MultiEraOutput::from_dijkstra(&other_key)),
        ]
        .into_iter()
        .map(|(x, output)| {
            (
                MultiEraInput::AlonzoCompatible(Box::new(std::borrow::Cow::Owned(x.into()))),
                output,
            )
        })
        .collect();
        let mut e = env();
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.minfee_a = 0;
        pp.minfee_b = 0;
        let run = |tx: &native::BlockTransaction<'_>, e: &Environment| {
            validate_txs(
                &[MultiEraTx::from_dijkstra(tx)],
                e,
                &utxos,
                &mut CertState::default(),
            )
        };
        // The annotation disagrees with the collateral balance, which the ledger reads only for a batch with redeemers.
        tx.transaction_body.collateral = native::NonEmptySet::from_vec(vec![collateral]);
        tx.transaction_body.total_collateral = Some(1);
        sign(&mut tx);
        let accepted = run(&tx, &e);
        assert!(accepted.is_ok(), "{accepted:?}");
        let mut changed = tx.clone();
        changed.transaction_body.collateral = native::NonEmptySet::from_vec(vec![missing]);
        sign(&mut changed);
        error(run(&changed, &e), "PostAlonzo(CollateralNotInUTxO)");
        let mut changed = tx.clone();
        changed.transaction_body.collateral = native::NonEmptySet::from_vec(vec![unsigned]);
        sign(&mut changed);
        error(run(&changed, &e), "PostAlonzo(VKWitnessMissing)");
        let mut changed = tx.clone();
        changed.transaction_body.collateral_return = Some(at(
            ShelleyPaymentPart::Key([0; 28].into()),
            ShelleyDelegationPart::Pointer(pallas_addresses::Pointer::new(1, 2, 3)),
            coin,
        ));
        sign(&mut changed);
        error(run(&changed, &e), "DijkstraPointerInCollateralReturn");
        let mut changed = tx.clone();
        changed.transaction_body.collateral_return = Some(at(
            ShelleyPaymentPart::Key([0; 28].into()),
            ShelleyDelegationPart::Null,
            1,
        ));
        sign(&mut changed);
        error(run(&changed, &e), "PostAlonzo(MinLovelaceUnreached)");
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.max_collateral_inputs = 0;
        error(run(&tx, &e), "PostAlonzo(TooManyCollaterals)");
    });
}
#[test]
fn dijkstra_size_fee_and_output_boundaries() {
    captured(|tx, output| {
        assert_eq!(read("control.mempool.hex").len(), 196);
        assert_eq!(read("control.block.hex").len(), 197);
        let mut e = env();
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.max_transaction_size = 196;
        pp.minfee_a = 1;
        pp.minfee_b = 200000 - 196;
        assert!(dispatch(&tx, &output, &e).is_ok());
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.minfee_b += 1;
        error(dispatch(&tx, &output, &e), "PostAlonzo(FeeBelowMin)");
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.minfee_b -= 1;
        pp.max_transaction_size = 195;
        error(dispatch(&tx, &output, &e), "PostAlonzo(MaxTxSizeExceeded)");
    });
    synthetic(|tx, input| {
        let output = MultiEraOutput::from_dijkstra(&input);
        let mut e = env();
        let out = MultiEraOutput::from_dijkstra(&tx.transaction_body.outputs[0]);
        let size = minicbor::to_vec(&tx.transaction_body.outputs[0])
            .unwrap()
            .len() as u64;
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.ada_per_utxo_byte = out.value().coin() / (160 + size);
        assert!(dispatch(&tx, &output, &e).is_ok());
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.ada_per_utxo_byte += 1;
        error(
            dispatch(&tx, &output, &e),
            "PostAlonzo(MinLovelaceUnreached)",
        );
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.ada_per_utxo_byte = 4310;
        pp.max_value_size = 4;
        error(dispatch(&tx, &output, &e), "PostAlonzo(MaxValSizeExceeded)");
    });
}
#[test]
fn dijkstra_balance_network_and_input_checks() {
    synthetic(|mut tx, input| {
        let output = MultiEraOutput::from_dijkstra(&input);
        tx.transaction_body.fee += 1;
        error(
            dispatch(&tx, &output, &env()),
            "PostAlonzo(PreservationOfValue)",
        );
        tx.transaction_body.fee -= 1;
        tx.transaction_body.network_id = Some(native::NetworkId::Mainnet);
        error(
            dispatch(&tx, &output, &env()),
            "PostAlonzo(TxWrongNetworkID)",
        );
        tx.transaction_body.network_id = None;
        let mut e = env();
        e.network_id = 1;
        error(
            dispatch(&tx, &output, &e),
            "PostAlonzo(OutputWrongNetworkID)",
        );
        let mut inputs = tx.transaction_body.inputs.to_vec();
        inputs.push(inputs[0].clone());
        tx.transaction_body.inputs = inputs.into();
        error(
            dispatch(&tx, &output, &env()),
            "DijkstraUnsupported(\"duplicate inputs\")",
        );
        tx.transaction_body.inputs = vec![].into();
        error(
            validate_txs(
                &[MultiEraTx::from_dijkstra(&tx)],
                &env(),
                &UTxOs::new(),
                &mut CertState::default(),
            ),
            "PostAlonzo(TxInsEmpty)",
        );
    });
    captured(|tx, _| {
        error(
            validate_txs(
                &[MultiEraTx::from_dijkstra(&tx)],
                &env(),
                &UTxOs::new(),
                &mut CertState::default(),
            ),
            "PostAlonzo(InputNotInUTxO)",
        )
    });
}
#[test]
fn dijkstra_an_empty_guards_set_is_no_guards() {
    synthetic(|tx, input| {
        let output = MultiEraOutput::from_dijkstra(&input);
        for set in [&[0x80][..], &[0x9f, 0xff], &[0xd9, 0x01, 0x02, 0x80]] {
            let mut raw = minicbor::to_vec(&tx.transaction_body).unwrap();
            raw[0] += 1;
            raw.push(14);
            raw.extend_from_slice(set);
            let mut changed = tx.clone();
            changed.transaction_body = minicbor::decode(&raw).unwrap();
            sign(&mut changed);
            assert_eq!(changed.transaction_body.guards, None);
            assert_eq!(
                format!("{:?}", dispatch(&changed, &output, &env())),
                "Ok(())",
                "{set:02x?}"
            );
        }
    });
}
#[test]
fn dijkstra_unsupported_fields_do_not_disappear_in_decode() {
    captured(|tx, output| {
        // Add each disallowed body key in original CBOR.
        // Most known keys use typed synthetic mutations elsewhere; null still must reject.
        for key in [
            4, 5, 7, 9, 11, 13, 14, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27,
        ] {
            let mut raw = tx.transaction_body.raw_cbor().to_vec();
            raw[0] += 1;
            let mut enc = minicbor::Encoder::new(Vec::new());
            enc.u64(key).unwrap().null().unwrap();
            raw.extend(enc.into_writer());
            // Optional nulls decode as None. The raw whitelist must still reject.
            let body = minicbor::decode(&raw).unwrap();
            let mut changed = tx.clone();
            changed.transaction_body = body;
            error(
                dispatch(&changed, &output, &env()),
                "DijkstraUnsupported(\"body fields\")",
            );
        }
        // A body or output key outside the CDDL is refused by typed decoding.
        let mut raw = tx.transaction_body.raw_cbor().to_vec();
        raw[0] += 1;
        let mut enc = minicbor::Encoder::new(Vec::new());
        enc.u64(99).unwrap().null().unwrap();
        raw.extend(enc.into_writer());
        let refused = minicbor::decode::<native::TransactionBody>(&raw).unwrap_err();
        assert!(refused.to_string().contains("unknown key 99"), "{refused}");
        let view = MultiEraOutput::from_dijkstra(&tx.transaction_body.outputs[0]);
        let mut enc = minicbor::Encoder::new(Vec::new());
        enc.map(3)
            .unwrap()
            .u8(0)
            .unwrap()
            .bytes(&view.address().unwrap().to_vec())
            .unwrap()
            .u8(1)
            .unwrap()
            .encode(view.value().into_alonzo())
            .unwrap()
            .u8(99)
            .unwrap()
            .null()
            .unwrap();
        let raw_output = enc.into_writer();
        let refused = minicbor::decode::<native::TransactionOutput>(&raw_output).unwrap_err();
        assert!(refused.to_string().contains("unknown key 99"), "{refused}");
        let raw = [0xa1, 0x08, 0x81, 0x41, 0x00]; // one PlutusV4 script under witness key 8
        let mut changed = tx.clone();
        changed.transaction_witness_set = minicbor::decode(&raw).unwrap();
        error(
            dispatch(&changed, &output, &env()),
            "PostAlonzo(UnneededPlutusV3Script)",
        );
        changed = tx.clone();
        changed.auxiliary_data = pallas_codec::utils::Nullable::Undefined;
        error(
            dispatch(&changed, &output, &env()),
            "PostAlonzo(MetadataHash)",
        );
        changed = tx.clone();
        changed.success = false;
        error(
            dispatch(&changed, &output, &env()),
            "DijkstraUnsupported(\"unsuccessful block transaction\")",
        );
        let mut e = env();
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.protocol_version = (13, 0);
        error(
            dispatch(&tx, &output, &e),
            "DijkstraUnsupported(\"protocol version (requires 12.0)\")",
        );
    });
}
#[test]
fn dijkstra_earlier_era_inputs_keep_their_eras() {
    captured(|tx, output| {
        let raw = output.encode();
        // Synthetic representation tests, not genuine earlier-era captures.
        for era in [
            Era::Shelley,
            Era::Allegra,
            Era::Mary,
            Era::Alonzo,
            Era::Babbage,
            Era::Conway,
        ] {
            let earlier = MultiEraOutput::decode(era, &raw).unwrap();
            assert_eq!(earlier.era(), era);
            assert!(dispatch(&tx, &earlier, &env()).is_ok());
        }
    });
}

#[test]
fn dijkstra_typed_features_reject_explicitly() {
    captured(|tx, output| {
        for field in 0..10 {
            let mut changed = tx.clone();
            let expected = match field {
                0 => {
                    changed.transaction_body.guards = Some(native::Guards::Credentials(
                        native::NonEmptySet::from_vec(vec![native::StakeCredential::ScriptHash(
                            [1; 28].into(),
                        )])
                        .unwrap(),
                    ));
                    "guard script without a witness"
                }
                1 => {
                    changed.transaction_body.required_top_level_guards = Some(
                        [(
                            native::StakeCredential::ScriptHash([1; 28].into()),
                            pallas_codec::utils::Nullable::Null,
                        )]
                        .into_iter()
                        .collect(),
                    );
                    "required guard outside the top guards"
                }
                2 => {
                    changed.transaction_body.direct_deposits = Some(Default::default());
                    "empty direct deposits"
                }
                3 => {
                    changed.transaction_body.account_balance_intervals = Some(Default::default());
                    "empty account balance intervals"
                }
                4 => {
                    changed.transaction_body.starting_account_balance_intervals =
                        Some(Default::default());
                    "empty starting account balance intervals"
                }
                5 => {
                    changed.transaction_body.treasury_value = Some(1);
                    "a treasury other than the ledger treasury"
                }
                6 => {
                    changed.transaction_body.total_collateral = Some(0);
                    "a collateral annotation without redeemers passes to the signature check"
                }
                7 => {
                    changed.transaction_body.reference_inputs =
                        native::NonEmptySet::from_vec(changed.transaction_body.inputs.to_vec());
                    "overlapping inputs pass to the signature check"
                }
                8 => {
                    changed.transaction_body.script_data_hash = Some([0; 32].into());
                    "script fields without script registration"
                }
                _ => {
                    changed.transaction_body.auxiliary_data_hash = Some([0; 32].into());
                    "auxiliary data"
                }
            };
            let expected = match field {
                0 => "PostAlonzo(ScriptWitnessMissing)".to_owned(),
                1 => "PostAlonzo(ReqSignerMissing)".to_owned(),
                2..=4 => format!("DijkstraMalformed({expected:?})"),
                6 | 7 => "PostAlonzo(VKWrongSignature)".to_owned(),
                5 => "DijkstraTreasuryValueMismatch".to_owned(),
                8 => "PostAlonzo(ScriptIntegrityHash)".to_owned(),
                _ => "PostAlonzo(MetadataHash)".to_owned(),
            };
            let result = dispatch(&changed, &output, &env());
            assert!(result.is_err(), "field {field} passes");
            error(result, &expected);
        }
        let sub_bytes = hex::decode("83a200800180a0f6").unwrap();
        let sub: native::SubTransaction = minicbor::decode(&sub_bytes).unwrap();
        let mut listing = tx.clone();
        listing.transaction_body.sub_transactions =
            native::NonEmptySet::from_vec(vec![sub.clone()]);
        error(
            dispatch(&listing, &output, &env()),
            "PostAlonzo(TxInsEmpty)",
        );
        // The same sub transaction with one PlutusV4 script under witness key 8.
        let v4_bytes = hex::decode("83a200800180a108814100f6").unwrap();
        let v4_sub: native::SubTransaction = minicbor::decode(&v4_bytes).unwrap();
        let mut changed = tx.clone();
        changed.transaction_body.sub_transactions = native::NonEmptySet::from_vec(vec![v4_sub]);
        #[cfg(feature = "phase2")]
        let malformed = "DijkstraMalformedScript";
        #[cfg(not(feature = "phase2"))]
        let malformed =
            "DijkstraUnsupported(\"new Plutus script validation requires phase2 feature\")";
        error(dispatch(&changed, &output, &env()), malformed);
        error(
            validate_txs(
                &[MultiEraTx::from_dijkstra_sub(&sub, &listing)],
                &env(),
                &UTxOs::new(),
                &mut CertState::default(),
            ),
            "DijkstraUnsupported(\"subtransactions\")",
        );
    });
}

#[test]
fn dijkstra_outputs_may_pay_to_pointer_addresses() {
    synthetic(|tx, input| {
        let output = MultiEraOutput::from_dijkstra(&input);
        assert!(dispatch(&tx, &output, &env()).is_ok());
        let mut tx = tx.clone();
        let mut outputs: Vec<_> = tx.transaction_body.outputs.iter().cloned().collect();
        let native::TransactionOutput::PostAlonzo(ref mut out) = outputs[0] else {
            unreachable!()
        };
        let Ok(pallas_addresses::Address::Shelley(address)) =
            pallas_addresses::Address::from_bytes(&out.address)
        else {
            unreachable!()
        };
        out.address = ShelleyAddress::new(
            Network::Testnet,
            address.payment().clone(),
            ShelleyDelegationPart::Pointer(pallas_addresses::Pointer::new(1, 2, 3)),
        )
        .to_vec()
        .into();
        tx.transaction_body.outputs = MaybeIndefArray::Def(outputs);
        sign(&mut tx);
        let result = dispatch(&tx, &output, &env());
        assert!(result.is_ok(), "{result:?}");
    });
}

fn plutus_v1_and_v2(bytes: &[u8]) -> [native::ScriptRef<'static>; 2] {
    [
        native::ScriptRef::PlutusV1Script(pallas_primitives::PlutusScript(bytes.to_vec().into())),
        native::ScriptRef::PlutusV2Script(pallas_primitives::PlutusScript(bytes.to_vec().into())),
    ]
}

fn plutus_v4() -> native::ScriptRef<'static> {
    native::ScriptRef::PlutusV4Script(pallas_primitives::PlutusScript(vec![1].into()))
}

fn with_script<'a>(
    output: &native::TransactionOutput<'a>,
    script: native::ScriptRef<'a>,
) -> native::TransactionOutput<'a> {
    let mut output = output.clone();
    let native::TransactionOutput::PostAlonzo(ref mut out) = output else {
        unreachable!()
    };
    out.script_ref = Some(pallas_codec::utils::CborWrap(script));
    output
}

fn with_new_script<'a>(
    tx: &native::BlockTransaction<'a>,
    script: native::ScriptRef<'a>,
) -> native::BlockTransaction<'a> {
    let mut tx = tx.clone();
    let outputs = tx.transaction_body.outputs.iter();
    let outputs = outputs
        .map(|output| with_script(output, script.clone()))
        .collect();
    tx.transaction_body.outputs = MaybeIndefArray::Def(outputs);
    sign(&mut tx);
    tx
}

#[test]
fn dijkstra_spent_plutus_scripts_no_purpose_needs_pass() {
    synthetic(|tx, input| {
        for script in plutus_v1_and_v2(&[1]).into_iter().chain([plutus_v4()]) {
            let input = with_script(&input, script);
            let result = dispatch(&tx, &MultiEraOutput::from_dijkstra(&input), &env());
            assert!(result.is_ok(), "{result:?}");
        }
    });
}

#[test]
fn dijkstra_only_a_v1_v2_or_v3_script_puts_the_batch_in_legacy_mode() {
    use native::Language::*;
    let legacy = |languages: &[native::Language]| {
        dijkstra::withdrawal_rule(&languages.iter().cloned().collect())
            == dijkstra_ledger::WithdrawalRule::Legacy
    };
    assert_eq!(
        [&[][..], &[PlutusV4]].map(legacy),
        [false, false],
        "native scripts alone or a V4 script"
    );
    assert_eq!(
        [
            &[PlutusV1][..],
            &[PlutusV2],
            &[PlutusV3],
            &[PlutusV3, PlutusV4]
        ]
        .map(legacy),
        [true, true, true, true],
        "a V1, V2 or V3 script, alone or beside a V4 script"
    );
}

#[test]
fn dijkstra_a_v4_guard_script_needs_its_guarding_redeemer() {
    synthetic(|mut tx, input| {
        use pallas_traverse::ComputeHash;
        let script = plutus_v4();
        let native::ScriptRef::PlutusV4Script(s) = &script else {
            unreachable!()
        };
        tx.transaction_body.guards = Some(native::Guards::Credentials(
            native::NonEmptySet::from_vec(vec![native::StakeCredential::ScriptHash(
                s.compute_hash(),
            )])
            .unwrap(),
        ));
        sign(&mut tx);
        let input = with_script(&input, script);
        let mut env = env();
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = env.prot_params else {
            unreachable!()
        };
        pp.cost_models_for_script_languages.plutus_v4 = Some(vec![]);
        error(
            dispatch(&tx, &MultiEraOutput::from_dijkstra(&input), &env),
            "PostAlonzo(RedeemerMissing)",
        );
    });
}

#[test]
fn dijkstra_a_needed_v1_v2_or_v4_script_without_a_cost_model_is_refused() {
    synthetic(|tx, input| {
        use pallas_traverse::ComputeHash;
        for script in plutus_v1_and_v2(&[1]).into_iter().chain([plutus_v4()]) {
            let hash = match &script {
                native::ScriptRef::PlutusV1Script(s) => s.compute_hash(),
                native::ScriptRef::PlutusV2Script(s) => s.compute_hash(),
                native::ScriptRef::PlutusV4Script(s) => s.compute_hash(),
                _ => unreachable!(),
            };
            let mut locked = with_script(&input, script);
            let native::TransactionOutput::PostAlonzo(ref mut out) = locked else {
                unreachable!()
            };
            let address = ShelleyAddress::new(
                Network::Testnet,
                ShelleyPaymentPart::Script(hash),
                ShelleyDelegationPart::Null,
            );
            out.address = address.to_vec().into();
            out.datum_option = Some(
                conway::DatumOption::Data(pallas_codec::utils::CborWrap(
                    conway::PlutusData::BigInt(conway::BigInt::Int(0.into())).into(),
                ))
                .into(),
            );
            error(
                dispatch(&tx, &MultiEraOutput::from_dijkstra(&locked), &env()),
                "DijkstraScriptContext(\"cost model\")",
            );
        }
    });
}

#[test]
fn dijkstra_new_v1_v2_and_v4_scripts_are_checked() {
    #[cfg(feature = "phase2")]
    let (well_formed, malformed) = (Some(well_formed_script()), "DijkstraMalformedScript");
    #[cfg(not(feature = "phase2"))]
    let (well_formed, malformed) = (
        None::<Vec<u8>>,
        "DijkstraUnsupported(\"new Plutus script validation requires phase2 feature\")",
    );
    let v4 = |bytes: &[u8]| {
        native::ScriptRef::PlutusV4Script(pallas_primitives::PlutusScript(bytes.to_vec().into()))
    };
    synthetic(|tx, input| {
        let output = MultiEraOutput::from_dijkstra(&input);
        for script in well_formed
            .iter()
            .flat_map(|bytes| plutus_v1_and_v2(bytes).into_iter().chain([v4(bytes)]))
        {
            let result = dispatch(&with_new_script(&tx, script), &output, &env());
            assert!(result.is_ok(), "{result:?}");
        }
        for script in plutus_v1_and_v2(&[1]).into_iter().chain([plutus_v4()]) {
            error(
                dispatch(&with_new_script(&tx, script), &output, &env()),
                malformed,
            );
        }
    });
}

pub(super) fn plutus_auxiliary(version: u8, bytes: &[u8]) -> native::AuxiliaryData<'static> {
    fn script<const V: usize>(bytes: &[u8]) -> Option<Vec<pallas_primitives::PlutusScript<V>>> {
        Some(vec![pallas_primitives::PlutusScript(bytes.to_vec().into())])
    }
    let mut data = native::PostAlonzoAuxiliaryData {
        metadata: None,
        native_scripts: None,
        plutus_v1_scripts: None,
        plutus_v2_scripts: None,
        plutus_v3_scripts: None,
        plutus_v4_scripts: None,
    };
    match version {
        1 => data.plutus_v1_scripts = script(bytes),
        2 => data.plutus_v2_scripts = script(bytes),
        3 => data.plutus_v3_scripts = script(bytes),
        4 => data.plutus_v4_scripts = script(bytes),
        _ => unreachable!(),
    }
    native::AuxiliaryData::PostAlonzo(data)
}

#[cfg(feature = "phase2")]
pub(super) fn well_formed_script() -> Vec<u8> {
    use amaru_uplc_native::{arena::Arena, flat, syn::parse_program};
    let arena = Arena::new();
    let version = amaru_kernel::ProtocolVersion::new(12, 0);
    let program = parse_program(&arena, "(program 1.0.0 (con integer 0))", version);
    let flat = flat::encode(program.into_result().unwrap()).unwrap();
    minicbor::to_vec(minicbor::bytes::ByteVec::from(flat)).unwrap()
}

fn elements(raw: &[u8]) -> Vec<&[u8]> {
    let mut d = minicbor::Decoder::new(raw);
    let count = d.array().unwrap().unwrap();
    let parts = (0..count)
        .map(|_| {
            let start = d.position();
            d.skip().unwrap();
            &raw[start..d.position()]
        })
        .collect();
    assert_eq!(d.position(), raw.len());
    parts
}
#[test]
fn dijkstra_capture_integrity_and_certified_original_input() {
    use pallas_codec::utils::KeepRaw;
    use pallas_traverse::OriginalHash;
    let provenance: serde_json::Value = serde_json::from_str(include_str!(
        "../../../test_data/musashi-phase1/payload-provenance.json"
    ))
    .unwrap();
    for (name, meta) in provenance.as_object().unwrap() {
        let bytes = read(name);
        assert_eq!(
            Hasher::<256>::hash(&bytes).to_string(),
            meta["blake2b_256"].as_str().unwrap()
        );
        assert_eq!(bytes.len() as u64, meta["bytes"].as_u64().unwrap());
    }
    for (name, slot, hash) in [
        (
            "control.block",
            1400007,
            "03e0996f992825fff54f0ef8aa9dc428b193dccc740c9037d74dca70502db1b5",
        ),
        (
            "producer-announcement.block",
            1391831,
            "ec52f0d1443744a9b18019ba51caed8342d15e9b42f524d286a8810287241890",
        ),
        (
            "producer-certification.block",
            1391855,
            "8a15b444a4943ee46438ae53b74f3fa8803e2da8e6e99efa0b64775f459b7d91",
        ),
    ] {
        let bytes = read(name);
        let block = MultiEraBlock::decode(&bytes).unwrap();
        assert_eq!(block.era(), Era::Dijkstra);
        assert_eq!(block.slot(), slot);
        assert_eq!(block.hash().to_string(), hash);
        let parts = elements(elements(&bytes)[1]);
        let native: native::Block = minicbor::decode(elements(&bytes)[1]).unwrap();
        assert_eq!(
            Hasher::<256>::hash(parts[1]),
            native.header.header_body.block_body_hash()
        );
        assert_eq!(
            parts[1].len() as u64,
            native.header.header_body.block_body_size()
        );
        if slot == 1400007 {
            let tx = &native.block_body.transactions[0];
            assert!(tx.success);
            assert_eq!(minicbor::to_vec(tx).unwrap(), read("control.block.hex"));
        }
    }
    let a = read("producer-announcement.block");
    let c = read("producer-certification.block");
    let a = MultiEraBlock::decode(&a).unwrap();
    let c = MultiEraBlock::decode(&c).unwrap();
    let ah = a.header();
    let ch = c.header();
    assert_eq!(ch.block_body_contains_leios_cert(), Some(true));
    // The chain of these blocks links each header to the Blake2b-256 of its parent's whole header.
    assert_eq!(ch.previous_hash(), Some(Hasher::<256>::hash(ah.cbor())));
    let announcement = ah.eb_announcement().unwrap();
    let commitments = read("producer-commitments.hex");
    let body: KeepRaw<native::EndorserBlock> = minicbor::decode(&commitments).unwrap();
    assert_eq!(body.original_hash(), announcement.eb_hash);
    assert_eq!(body.len(), 2340);
    let wire = read("control-producer.wire.hex");
    let raw = minicbor::Decoder::new(&wire).bytes().unwrap();
    let (hash, size) = body.get(23).unwrap();
    assert_eq!(Hasher::<256>::hash(raw), *hash);
    assert_eq!(raw.len(), *size as usize);
    let producer = MultiEraTx::decode_for_era(Era::Dijkstra, raw).unwrap();
    assert_eq!(
        producer.hash().to_string(),
        "884c9befc41220fbfb2026a79e2a0a293797a0de0f29f6e3ce13977fe7329e6f"
    );
    // Compare an original CBOR output slice, not a reconstructed output.
    let mut d = minicbor::Decoder::new(elements(raw)[0]);
    let mut original = None;
    for _ in 0..d.map().unwrap().unwrap() {
        let key = d.u64().unwrap();
        let start = d.position();
        d.skip().unwrap();
        if key == 1 {
            original = Some(elements(&d.input()[start..d.position()])[1]);
        }
    }
    assert_eq!(original.unwrap(), read("control.input.hex"));
    captured(|tx, output| {
        assert_eq!(
            tx.transaction_body.inputs[0].transaction_id,
            producer.hash()
        );
        assert_eq!(tx.transaction_body.inputs[0].index, 1);
        assert_eq!(output.encode(), original.unwrap());
        assert_eq!(output.era(), Era::Dijkstra);
    });
}

#[test]
fn dijkstra_output_subset_and_checked_arithmetic() {
    synthetic(|tx, input| {
        for feature in 0..4 {
            let mut changed = input.clone();
            let native::TransactionOutput::PostAlonzo(ref mut out) = changed else {
                unreachable!()
            };
            match feature {
                0 => {
                    out.datum_option = Some(native::DatumOption::Hash([0; 32].into()).into());
                }
                1 => {
                    out.value = conway::Value::Multiasset(
                        1,
                        vec![(
                            [0; 28].into(),
                            vec![(vec![1].into(), 1.try_into().unwrap())]
                                .into_iter()
                                .collect(),
                        )]
                        .into_iter()
                        .collect(),
                    )
                    .try_into()
                    .unwrap();
                }
                2 => {
                    out.address = ShelleyAddress::new(
                        Network::Testnet,
                        ShelleyPaymentPart::Script([0; 28].into()),
                        ShelleyDelegationPart::Null,
                    )
                    .to_vec()
                    .into();
                }
                _ => {
                    out.address = ShelleyAddress::new(
                        Network::Testnet,
                        ShelleyPaymentPart::Key([0; 28].into()),
                        ShelleyDelegationPart::Pointer(pallas_addresses::Pointer::new(1, 2, 3)),
                    )
                    .to_vec()
                    .into();
                }
            }
            let result = dispatch(&tx, &MultiEraOutput::from_dijkstra(&changed), &env());
            match feature {
                0 => assert!(result.is_ok(), "a key input may carry a datum"),
                1 => error(result, "PostAlonzo(PreservationOfValue)"),
                // A missing script is detected before choosing its language parameters.
                2 => error(result, "PostAlonzo(ScriptWitnessMissing)"),
                // Pointer delegation plays no part in spending; only the payment key is missing.
                _ => error(result, "PostAlonzo(VKWitnessMissing)"),
            }
        }
        let output = MultiEraOutput::from_dijkstra(&input);
        let mut e = env();
        let MultiEraProtocolParameters::Dijkstra(ref mut pp) = e.prot_params else {
            unreachable!()
        };
        pp.ada_per_utxo_byte = u64::MAX;
        error(dispatch(&tx, &output, &e), "PostAlonzo(NegativeValue)");
        let mut changed = tx.clone();
        let mut outputs = changed.transaction_body.outputs.clone().to_vec();
        let native::TransactionOutput::PostAlonzo(ref mut out) = outputs[0] else {
            unreachable!()
        };
        out.value = coin_value(u64::MAX);
        changed.transaction_body.outputs = MaybeIndefArray::Def(outputs);
        error(
            dispatch(&changed, &output, &env()),
            "PostAlonzo(NegativeValue)",
        );
        // Supported body/witness fields duplicated in raw CBOR also fail closed.
        let mut raw = tx.transaction_body.raw_cbor().to_vec();
        if raw.is_empty() {
            raw = minicbor::to_vec(&tx.transaction_body).unwrap();
        }
        raw[0] += 1;
        raw.extend([0x02, 0x00]);
        changed = tx.clone();
        changed.transaction_body = minicbor::decode(&raw).unwrap();
        error(
            dispatch(&changed, &output, &env()),
            "DijkstraUnsupported(\"body fields\")",
        );
    });
}
