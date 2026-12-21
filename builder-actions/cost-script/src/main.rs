//! Costs the script of a transaction and compares the execution units.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::process::ExitCode;
use std::sync::Arc;

use builder_actions::action::{self, answer};
use builder_actions::chain::Chain;
use builder_actions::compare::same;
use builder_actions::outcome::{IntoStop, Stop};
use builder_actions::transactions::{sample, script_spend};
use pallas::codec::utils::Nullable;
use pallas::ledger::primitives::{self, conway, dijkstra};
use pallas::ledger::traverse::{Era, MultiEraTx};
use pallas::ledger::validate::phase2::error::Error;
use pallas::ledger::validate::phase2::evaluate_tx;
use pallas::ledger::validate::phase2::script_context::SlotConfig;
use pallas::ledger::validate::utils::{
    DijkstraProtParams, EraCbor, MultiEraProtocolParameters, TxoRef, UtxoMap,
};
use pallas::network::facades::NodeClient;
use pallas::network::miniprotocols::localstate::queries_v16::dijkstra::{
    ExUnits, ProtocolParam, RationalNumber, get_current_pparams,
};
use pallas::network::miniprotocols::localstate::queries_v16::get_current_era;
use pallas::network::miniprotocols::localtxsubmission::SMaybe;
use serde_json::{Value, json};

const SLOT_MILLISECONDS: u64 = 100;
const EPOCH_SLOTS: u64 = 500;

fn main() -> ExitCode {
    action::main(cost)
}

async fn cost(chain: Arc<Chain>) -> Result<Vec<String>, Stop> {
    let (sample, _) = sample(&chain)?;
    let spend = script_spend(&chain, &sample.contents.id)?;
    let reference: Vec<Value> = chain.cli_json(&[
        "dijkstra",
        "transaction",
        "calculate-plutus-script-cost",
        "online",
        "--tx-file",
        &spend.file,
    ])?;
    let reference: Vec<_> = reference
        .iter()
        .map(|script| script["executionUnits"].clone())
        .collect();

    let connect = NodeClient::connect(&chain.socket, chain.magic);
    let mut client = answer("NodeClient::connect", connect).await?;
    let state = client.statequery();
    answer("localstate acquire", state.acquire(None)).await?;
    let era = answer("get_current_era", get_current_era(state)).await?;
    let queried = answer("get_current_pparams", get_current_pparams(state, era)).await?;

    let system_start = chain
        .system_start
        .parse::<chrono::DateTime<chrono::FixedOffset>>()
        .or_setup("reading the start of the chain")?;
    let slots = SlotConfig {
        slot_length: SLOT_MILLISECONDS,
        zero_slot: 0,
        zero_time: system_start.timestamp_millis() as u64,
    };
    let parameters = MultiEraProtocolParameters::Dijkstra(parameters(&queried, system_start)?);

    let sample = hex::decode(&sample.cbor).or_setup("reading a transaction of cardano-cli")?;
    let sample =
        MultiEraTx::decode_for_era(Era::Dijkstra, &sample).or_gap("MultiEraTx::decode_for_era")?;
    let utxos: UtxoMap = sample
        .outputs()
        .iter()
        .zip(0..)
        .map(|(output, index)| {
            let id = TxoRef(sample.hash(), index);
            (id, EraCbor(Era::Dijkstra, output.encode()))
        })
        .collect();
    let spend = hex::decode(&spend.cbor).or_setup("reading a transaction of cardano-cli")?;
    let spend =
        MultiEraTx::decode_for_era(Era::Dijkstra, &spend).or_gap("MultiEraTx::decode_for_era")?;

    let costs = match evaluate_tx(&spend, &parameters, &utxos, &slots) {
        Ok(costs) => costs,
        Err(Error::WrongEra()) => {
            return Err(Stop::Gap(
                "known gap: phase2::evaluate_tx returned WrongEra, since it evaluates the scripts \
                 of transactions up to Conway"
                    .into(),
            ));
        }
        Err(error) => return Err(Stop::Gap(format!("phase2::evaluate_tx returned {error:?}"))),
    };
    let costs: Vec<_> = costs
        .iter()
        .map(|cost| json!({"memory": cost.units.mem, "steps": cost.units.steps}))
        .collect();

    Ok(vec![same(
        "the execution units of a Plutus V3 spend",
        &reference,
        &costs,
    )?])
}

fn parameters(
    queried: &ProtocolParam,
    system_start: chrono::DateTime<chrono::FixedOffset>,
) -> Result<DijkstraProtParams, Stop> {
    let models = &queried.cost_models_for_script_languages;
    let pool = &queried.pool_voting_thresholds;
    let drep = &queried.drep_voting_thresholds;

    Ok(DijkstraProtParams {
        system_start,
        epoch_length: EPOCH_SLOTS,
        slot_length: SLOT_MILLISECONDS,
        minfee_a: queried.minfee_a,
        minfee_b: queried.minfee_b,
        max_block_body_size: queried.max_block_body_size,
        max_transaction_size: queried.max_transaction_size,
        max_block_header_size: queried.max_block_header_size.into(),
        key_deposit: (&queried.key_deposit).into(),
        pool_deposit: (&queried.pool_deposit).into(),
        desired_number_of_stake_pools: queried.desired_number_of_stake_pools.into(),
        protocol_version: queried.protocol_version,
        min_pool_cost: (&queried.min_pool_cost).into(),
        ada_per_utxo_byte: (&queried.ada_per_utxo_byte).into(),
        cost_models_for_script_languages: dijkstra::CostModels {
            plutus_v1: models.plutus_v1.clone(),
            plutus_v2: models.plutus_v2.clone(),
            plutus_v3: models.plutus_v3.clone(),
            plutus_v4: models.plutus_v4.clone(),
            unknown: by_language(&models.unknown)?,
        },
        execution_costs: primitives::ExUnitPrices {
            mem_price: ratio(&queried.execution_costs.mem_price),
            step_price: ratio(&queried.execution_costs.step_price),
        },
        max_tx_ex_units: units(&queried.max_tx_ex_units),
        max_block_ex_units: units(&queried.max_block_ex_units),
        max_value_size: queried.max_value_size,
        collateral_percentage: queried.collateral_percentage.into(),
        max_collateral_inputs: queried.max_collateral_inputs.into(),
        expansion_rate: ratio(&queried.expansion_rate),
        treasury_growth_rate: ratio(&queried.treasury_growth_rate),
        maximum_epoch: queried.maximum_epoch.into(),
        pool_pledge_influence: ratio(&queried.pool_pledge_influence),
        pool_voting_thresholds: conway::PoolVotingThresholds {
            motion_no_confidence: ratio(&pool.motion_no_confidence),
            committee_normal: ratio(&pool.committee_normal),
            committee_no_confidence: ratio(&pool.committee_no_confidence),
            hard_fork_initiation: ratio(&pool.hard_fork_initiation),
            security_voting_threshold: ratio(&pool.pp_security_group),
        },
        drep_voting_thresholds: conway::DRepVotingThresholds {
            motion_no_confidence: ratio(&drep.motion_no_confidence),
            committee_normal: ratio(&drep.committee_normal),
            committee_no_confidence: ratio(&drep.committee_no_confidence),
            update_constitution: ratio(&drep.update_to_constitution),
            hard_fork_initiation: ratio(&drep.hard_fork_initiation),
            pp_network_group: ratio(&drep.pp_network_group),
            pp_economic_group: ratio(&drep.pp_economic_group),
            pp_technical_group: ratio(&drep.pp_technical_group),
            pp_governance_group: ratio(&drep.pp_gov_group),
            treasury_withdrawal: ratio(&drep.treasury_withdrawal),
        },
        min_committee_size: queried.min_committee_size.into(),
        committee_term_limit: queried.committee_term_limit.into(),
        governance_action_validity_period: queried.governance_action_validity_period.into(),
        governance_action_deposit: (&queried.governance_action_deposit).into(),
        drep_deposit: (&queried.drep_deposit).into(),
        drep_inactivity_period: queried.drep_inactivity_period.into(),
        minfee_refscript_cost_per_byte: ratio(&queried.minfee_refscript_cost_per_byte),
        max_ref_script_size_per_block: queried.max_ref_script_size_per_block,
        max_ref_script_size_per_tx: queried.max_ref_script_size_per_tx,
        ref_script_cost_stride: queried.ref_script_cost_stride.get(),
        ref_script_cost_multiplier: ratio(&queried.ref_script_cost_multiplier),
        max_pledge_leverage: match &queried.max_pledge_leverage {
            Nullable::Some(leverage) => Some(ratio(leverage)),
            Nullable::Null | Nullable::Undefined => None,
        },
        min_pool_margin: ratio(&queried.min_pool_margin),
        leios_announcement_period_length: queried.leios_announcement_period_length,
        leios_vote_period_length: queried.leios_vote_period_length,
        leios_diffusion_period_length: queried.leios_diffusion_period_length,
        leios_committee_size: queried.leios_committee_size,
        leios_quorum_stake_threshold: ratio(&queried.leios_quorum_stake_threshold),
        max_endorser_block_references_size: queried.max_endorser_block_references_size,
        max_endorser_block_txs_size: queried.max_endorser_block_txs_size,
        max_endorser_block_ex_units: units(&queried.max_endorser_block_execution_units),
        max_ref_script_size_per_endorser_block: queried.max_ref_script_size_per_endorser_block,
        peras_min_candidate_block_age: queried.peras_min_candidate_block_age,
        peras_healing_factor: ratio(&queried.peras_healing_factor),
        peras_cert_boost: queried.peras_cert_boost,
        peras_target_committee_size: queried.peras_target_committee_size,
        peras_bootstrap_round: match &queried.peras_bootstrap_round {
            SMaybe::Some(round) => Some(*round),
            SMaybe::None => None,
        },
        peras_quorum_threshold_safety_margin: ratio(&queried.peras_quorum_threshold_safety_margin),
        ref_inputs_cost_per_multi_asset_byte: (&queried.ref_inputs_cost_per_multi_asset_byte)
            .into(),
        ref_inputs_cost_per_datum_byte: (&queried.ref_inputs_cost_per_datum_byte).into(),
    })
}

/// Cost models by a language key of the width pallas-primitives gives it.
fn by_language<K: TryFrom<u64, Error: Debug> + Ord>(
    models: &BTreeMap<u64, Vec<i64>>,
) -> Result<BTreeMap<K, Vec<i64>>, Stop> {
    models
        .iter()
        .map(|(language, model)| Ok((K::try_from(*language)?, model.clone())))
        .collect::<Result<_, K::Error>>()
        .or_gap("converting a cost model language")
}

fn ratio(ratio: &RationalNumber) -> primitives::RationalNumber {
    primitives::RationalNumber {
        numerator: ratio.numerator,
        denominator: ratio.denominator,
    }
}

fn units(units: &ExUnits) -> primitives::ExUnits {
    primitives::ExUnits {
        mem: units.mem,
        steps: units.steps,
    }
}
