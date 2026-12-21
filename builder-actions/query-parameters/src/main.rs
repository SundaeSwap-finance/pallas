//! Queries the protocol parameters and compares every one of them.
#![recursion_limit = "256"]

use std::process::ExitCode;
use std::sync::Arc;

use builder_actions::action::{self, answer};
use builder_actions::chain::Chain;
use builder_actions::compare::same;
use builder_actions::outcome::Stop;
use pallas::codec::utils::Nullable;
use pallas::network::facades::NodeClient;
use pallas::network::miniprotocols::localstate::queries_v16::dijkstra::{
    CostModels, ExUnits, ProtocolParam, RationalNumber, get_current_pparams,
};
use pallas::network::miniprotocols::localstate::queries_v16::get_current_era;
use pallas::network::miniprotocols::localtxsubmission::SMaybe;
use serde_json::{Map, Value, json};

fn main() -> ExitCode {
    action::main(query)
}

async fn query(chain: Arc<Chain>) -> Result<Vec<String>, Stop> {
    let connect = NodeClient::connect(&chain.socket, chain.magic);
    let mut client = answer("NodeClient::connect", connect).await?;
    let state = client.statequery();
    answer("localstate acquire", state.acquire(None)).await?;
    let era = answer("get_current_era", get_current_era(state)).await?;
    let parameters = answer("get_current_pparams", get_current_pparams(state, era)).await?;

    let reference = chain.protocol_parameters()?;
    let count = reference.as_object().map_or(0, Map::len);

    Ok(vec![same(
        &format!("{count} protocol parameters"),
        &reference,
        &cli_form(&parameters),
    )?])
}

/// The parameters in the form cardano-cli prints.
fn cli_form(parameters: &ProtocolParam) -> Value {
    let pool = &parameters.pool_voting_thresholds;
    let drep = &parameters.drep_voting_thresholds;
    let coin = |coin: &pallas::codec::utils::AnyUInt| u64::from(coin);

    json!({
        "collateralPercentage": parameters.collateral_percentage,
        "committeeMaxTermLength": parameters.committee_term_limit,
        "committeeMinSize": parameters.min_committee_size,
        "costModels": cost_models(&parameters.cost_models_for_script_languages),
        "dRepActivity": parameters.drep_inactivity_period,
        "dRepDeposit": coin(&parameters.drep_deposit),
        "dRepVotingThresholds": {
            "committeeNoConfidence": ratio(&drep.committee_no_confidence),
            "committeeNormal": ratio(&drep.committee_normal),
            "hardForkInitiation": ratio(&drep.hard_fork_initiation),
            "motionNoConfidence": ratio(&drep.motion_no_confidence),
            "ppEconomicGroup": ratio(&drep.pp_economic_group),
            "ppGovGroup": ratio(&drep.pp_gov_group),
            "ppNetworkGroup": ratio(&drep.pp_network_group),
            "ppTechnicalGroup": ratio(&drep.pp_technical_group),
            "treasuryWithdrawal": ratio(&drep.treasury_withdrawal),
            "updateToConstitution": ratio(&drep.update_to_constitution),
        },
        "executionUnitPrices": {
            "priceMemory": ratio(&parameters.execution_costs.mem_price),
            "priceSteps": ratio(&parameters.execution_costs.step_price),
        },
        "govActionDeposit": coin(&parameters.governance_action_deposit),
        "govActionLifetime": parameters.governance_action_validity_period,
        "leiosAnnouncementPeriodLength": parameters.leios_announcement_period_length,
        "leiosCommitteeSize": parameters.leios_committee_size,
        "leiosDiffusionPeriodLength": parameters.leios_diffusion_period_length,
        "leiosQuorumStakeThreshold": ratio(&parameters.leios_quorum_stake_threshold),
        "leiosVotePeriodLength": parameters.leios_vote_period_length,
        "maxBlockBodySize": parameters.max_block_body_size,
        "maxBlockExecutionUnits": units(&parameters.max_block_ex_units),
        "maxBlockHeaderSize": parameters.max_block_header_size,
        "maxCollateralInputs": parameters.max_collateral_inputs,
        "maxEndorserBlockExecutionUnits": units(&parameters.max_endorser_block_execution_units),
        "maxEndorserBlockReferencesSize": parameters.max_endorser_block_references_size,
        "maxEndorserBlockTxsSize": parameters.max_endorser_block_txs_size,
        "maxPledgeLeverage": match &parameters.max_pledge_leverage {
            Nullable::Some(leverage) => ratio(leverage),
            Nullable::Null | Nullable::Undefined => Value::Null,
        },
        "maxRefScriptSizePerBlock": parameters.max_ref_script_size_per_block,
        "maxRefScriptSizePerEndorserBlock": parameters.max_ref_script_size_per_endorser_block,
        "maxRefScriptSizePerTx": parameters.max_ref_script_size_per_tx,
        "maxTxExecutionUnits": units(&parameters.max_tx_ex_units),
        "maxTxSize": parameters.max_transaction_size,
        "maxValueSize": parameters.max_value_size,
        "minFeeRefScriptCostPerByte": ratio(&parameters.minfee_refscript_cost_per_byte),
        "minPoolCost": coin(&parameters.min_pool_cost),
        "minPoolMargin": ratio(&parameters.min_pool_margin),
        "monetaryExpansion": ratio(&parameters.expansion_rate),
        "perasBootstrapRound": match &parameters.peras_bootstrap_round {
            SMaybe::Some(round) => json!(round),
            SMaybe::None => Value::Null,
        },
        "perasCertBoost": parameters.peras_cert_boost,
        "perasHealingFactor": ratio(&parameters.peras_healing_factor),
        "perasMinCandidateBlockAge": parameters.peras_min_candidate_block_age,
        "perasQuorumThresholdSafetyMargin":
            ratio(&parameters.peras_quorum_threshold_safety_margin),
        "perasTargetCommitteeSize": parameters.peras_target_committee_size,
        "poolPledgeInfluence": ratio(&parameters.pool_pledge_influence),
        "poolRetireMaxEpoch": parameters.maximum_epoch,
        "poolVotingThresholds": {
            "committeeNoConfidence": ratio(&pool.committee_no_confidence),
            "committeeNormal": ratio(&pool.committee_normal),
            "hardForkInitiation": ratio(&pool.hard_fork_initiation),
            "motionNoConfidence": ratio(&pool.motion_no_confidence),
            "ppSecurityGroup": ratio(&pool.pp_security_group),
        },
        "protocolVersion": {
            "major": parameters.protocol_version.0,
            "minor": parameters.protocol_version.1,
        },
        "refInputsCostPerDatumByte": coin(&parameters.ref_inputs_cost_per_datum_byte),
        "refInputsCostPerMultiAssetByte": coin(&parameters.ref_inputs_cost_per_multi_asset_byte),
        "refScriptCostMultiplier": ratio(&parameters.ref_script_cost_multiplier),
        "refScriptCostStride": parameters.ref_script_cost_stride,
        "stakeAddressDeposit": coin(&parameters.key_deposit),
        "stakePoolDeposit": coin(&parameters.pool_deposit),
        "stakePoolTargetNum": parameters.desired_number_of_stake_pools,
        "treasuryCut": ratio(&parameters.treasury_growth_rate),
        "txFeeFixed": parameters.minfee_b,
        "txFeePerByte": parameters.minfee_a,
        "utxoCostPerByte": coin(&parameters.ada_per_utxo_byte),
    })
}

fn ratio(ratio: &RationalNumber) -> Value {
    json!(ratio.numerator as f64 / ratio.denominator as f64)
}

fn units(units: &ExUnits) -> Value {
    json!({"memory": units.mem, "steps": units.steps})
}

fn cost_models(models: &CostModels) -> Value {
    let named = [
        ("PlutusV1", &models.plutus_v1),
        ("PlutusV2", &models.plutus_v2),
        ("PlutusV3", &models.plutus_v3),
        ("PlutusV4", &models.plutus_v4),
    ];
    let named = named
        .into_iter()
        .filter_map(|(name, model)| Some((name.to_string(), json!(model.as_ref()?))));
    let unknown = models
        .unknown
        .iter()
        .map(|(key, model)| (key.to_string(), json!(model)));

    Value::Object(named.chain(unknown).collect())
}
