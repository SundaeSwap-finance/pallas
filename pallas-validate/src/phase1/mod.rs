//! Logic for validating and applying new blocks and txs to the chain state

pub mod alonzo;
pub mod babbage;
pub mod byron;
pub mod conway;
#[cfg(feature = "unstable")]
pub mod dijkstra;
#[cfg(all(test, feature = "unstable"))]
mod dijkstra_batch_tests;
#[cfg(feature = "unstable")]
pub(crate) mod dijkstra_ledger;
#[cfg(all(test, feature = "unstable"))]
mod dijkstra_native_tests;
#[cfg(all(test, feature = "unstable"))]
pub(crate) mod dijkstra_records_tests;
#[cfg(all(test, feature = "unstable"))]
pub(crate) mod dijkstra_registration_tests;
#[cfg(all(test, feature = "unstable"))]
mod dijkstra_tests;
pub mod shelley_ma;

use alonzo::validate_alonzo_tx;
use babbage::validate_babbage_tx;
use byron::validate_byron_tx;
use conway::validate_conway_tx;
use pallas_primitives::alonzo::TransactionIndex;
use pallas_traverse::{Era, MultiEraTx};
use shelley_ma::validate_shelley_ma_tx;

use crate::utils::{
    CertState, Environment, MultiEraProtocolParameters, UTxOs,
    ValidationError::{
        EnvMissingAccountState, PParamsByronDoesntNeedAccountState, TxAndProtParamsDiffer,
    },
    ValidationResult,
};

/// Ledger sequence rule: LEDGERS
pub fn validate_txs(
    metxs: &[MultiEraTx],
    env: &Environment,
    utxos: &UTxOs,
    cert_state: &mut CertState,
) -> ValidationResult {
    let mut delta_state: CertState = cert_state.clone();
    for (txix, metx) in metxs.iter().enumerate() {
        validate_tx(metx, txix.try_into().unwrap(), env, utxos, &mut delta_state)?;
    }
    *cert_state = delta_state;
    Ok(())
}

/// Ledger inference rule: LEDGER
pub fn validate_tx(
    metx: &MultiEraTx,
    txix: TransactionIndex,
    env: &Environment,
    utxos: &UTxOs,
    cert_state: &mut CertState,
) -> ValidationResult {
    let pp_acnt = (env.prot_params(), env.acnt());
    match pp_acnt {
        (MultiEraProtocolParameters::Byron(bpp), None) => match metx {
            MultiEraTx::Byron(mtxp) => validate_byron_tx(mtxp, utxos, bpp, env.prot_magic()),
            _ => Err(TxAndProtParamsDiffer),
        },
        (MultiEraProtocolParameters::Byron(_), Some(_)) => Err(PParamsByronDoesntNeedAccountState),
        (MultiEraProtocolParameters::Shelley(spp), Some(acnt)) => match metx {
            MultiEraTx::AlonzoCompatible(mtx, Era::Shelley)
            | MultiEraTx::AlonzoCompatible(mtx, Era::Allegra)
            | MultiEraTx::AlonzoCompatible(mtx, Era::Mary) => validate_shelley_ma_tx(
                mtx,
                txix,
                utxos,
                cert_state,
                spp,
                acnt,
                env.block_slot(),
                env.network_id(),
                &metx.era(),
            ),
            _ => Err(TxAndProtParamsDiffer),
        },
        (MultiEraProtocolParameters::Alonzo(app), _) => match metx {
            MultiEraTx::AlonzoCompatible(mtx, Era::Alonzo) => {
                validate_alonzo_tx(mtx, utxos, app, env.block_slot(), env.network_id())
            }
            _ => Err(TxAndProtParamsDiffer),
        },
        (MultiEraProtocolParameters::Babbage(bpp), _) => match metx {
            MultiEraTx::Babbage(mtx) => validate_babbage_tx(
                mtx,
                utxos,
                bpp,
                env.block_slot(),
                env.prot_magic(),
                env.network_id(),
            ),
            _ => Err(TxAndProtParamsDiffer),
        },
        (MultiEraProtocolParameters::Conway(cpp), _) => match metx {
            MultiEraTx::Conway(mtx) => {
                validate_conway_tx(mtx, utxos, cpp, env.block_slot(), env.network_id())
            }
            _ => Err(TxAndProtParamsDiffer),
        },
        #[cfg(feature = "unstable")]
        (MultiEraProtocolParameters::Dijkstra(pp), _) => match metx {
            MultiEraTx::Dijkstra(tx) => {
                apply_dijkstra_tx(&block_form(tx), env, pp, utxos, cert_state, None)
            }
            MultiEraTx::DijkstraSub(..) => Err(crate::utils::ValidationError::DijkstraUnsupported(
                crate::utils::UnsupportedFeature::Subtransactions,
            )),
            _ => Err(TxAndProtParamsDiffer),
        },
        (_, None) => Err(EnvMissingAccountState),
    }
}

/// Validate with explicit historical time information for Dijkstra Plutus.
/// Earlier eras retain their existing validation entry point. Supply the same
/// context to native phase two.
#[cfg(feature = "unstable")]
pub fn validate_tx_with_time(
    metx: &MultiEraTx,
    txix: TransactionIndex,
    env: &Environment,
    utxos: &UTxOs,
    cert_state: &mut CertState,
    time: &crate::utils::DijkstraTimeContext,
) -> ValidationResult {
    if let (MultiEraProtocolParameters::Dijkstra(pp), MultiEraTx::Dijkstra(tx)) =
        (env.prot_params(), metx)
    {
        return apply_dijkstra_tx(&block_form(tx), env, pp, utxos, cert_state, Some(time));
    }
    validate_tx(metx, txix, env, utxos, cert_state)
}

/// The block form of a Dijkstra transaction, valid when it was read in the mempool form.
#[cfg(feature = "unstable")]
fn block_form<'b>(
    tx: &pallas_primitives::dijkstra::Tx<'b>,
) -> pallas_primitives::dijkstra::BlockTransaction<'b> {
    pallas_primitives::dijkstra::BlockTransaction {
        transaction_body: tx.transaction_body.clone(),
        transaction_witness_set: tx.transaction_witness_set.clone(),
        auxiliary_data: tx.auxiliary_data.clone(),
        success: match tx.form {
            pallas_primitives::dijkstra::TxForm::Block { success } => success,
            pallas_primitives::dijkstra::TxForm::Mempool => true,
        },
    }
}

/// Validates a Dijkstra transaction and applies its changes to `cert_state`.
#[cfg(feature = "unstable")]
fn apply_dijkstra_tx(
    tx: &pallas_primitives::dijkstra::BlockTransaction<'_>,
    env: &Environment,
    pp: &crate::utils::DijkstraProtParams,
    utxos: &UTxOs,
    cert_state: &mut CertState,
    time: Option<&crate::utils::DijkstraTimeContext>,
) -> ValidationResult {
    let delta = dijkstra::validate_dijkstra_tx_inner(
        tx,
        utxos,
        pp,
        env.block_slot(),
        env.network_id(),
        &cert_state.dijkstra,
        time,
    )?;
    cert_state.dijkstra.apply(delta);
    Ok(())
}

#[cfg(all(test, feature = "unstable"))]
mod dijkstra_transaction_tests;
