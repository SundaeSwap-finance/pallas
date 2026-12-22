//! The step of a local chain from protocol 11 to 12 by a hard fork governance
//! action.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::chain::{Chain, Tip};
use crate::compare::same;
use crate::outcome::{IntoStop, Stop};
use crate::transactions::Signed;

const BEFORE: &str = "Conway";
const AFTER: &str = "Dijkstra";

/// The last epoch in which the action can be enacted when it is submitted in
/// epoch 0 or 1.
const LAST_EPOCH: u64 = 3;

const FEE: u64 = 1_000_000;

/// The last block of the chain and its place in the epochs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpochTip {
    #[serde(flatten)]
    pub tip: Tip,
    pub era: String,
    pub epoch: u64,
    pub slot_in_epoch: u64,
}

/// A block as pallas reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub tip: Tip,
    pub era: String,
    pub previous_hash: Option<String>,
}

/// Changes the files `cardano-testnet create-env` wrote to `directory`, so that
/// the chain starts at protocol 11 and a hard fork action needs no votes.
pub fn configure(directory: &Path) -> Result<(), String> {
    edit(&directory.join("shelley-genesis.json"), start_at_11)?;
    edit(&directory.join("conway-genesis.json"), need_no_votes)?;
    edit(
        &directory.join("configuration.yaml"),
        remove_dijkstra_at_epoch,
    )
}

fn edit(path: &Path, change: fn(&mut Value) -> Result<(), String>) -> Result<(), String> {
    let name = path.display();
    let file = std::fs::read(path).map_err(|error| format!("reading {name}: {error}"))?;
    let mut value =
        serde_json::from_slice(&file).map_err(|error| format!("parsing {name}: {error}"))?;
    change(&mut value).map_err(|error| format!("changing {name}: {error}"))?;
    std::fs::write(path, value.to_string()).map_err(|error| format!("writing {name}: {error}"))
}

/// Replaces the value at `pointer`, which has to be present.
fn replace(file: &mut Value, pointer: &str, value: Value) -> Result<(), String> {
    *file
        .pointer_mut(pointer)
        .ok_or_else(|| format!("{pointer} is absent"))? = value;
    Ok(())
}

fn start_at_11(genesis: &mut Value) -> Result<(), String> {
    replace(genesis, "/protocolParams/protocolVersion/major", json!(11))
}

fn need_no_votes(genesis: &mut Value) -> Result<(), String> {
    for (pointer, value) in [
        ("/committee", json!({"members": {}, "threshold": 0})),
        ("/committeeMinSize", json!(0)),
        ("/poolVotingThresholds/hardForkInitiation", json!(0)),
        ("/dRepVotingThresholds/hardForkInitiation", json!(0)),
    ] {
        replace(genesis, pointer, value)?;
    }
    Ok(())
}

/// Removes the epoch at which the node enters the Dijkstra era without a
/// governance action.
fn remove_dijkstra_at_epoch(configuration: &mut Value) -> Result<(), String> {
    configuration
        .pointer_mut("/Configuration/Testing")
        .and_then(Value::as_object_mut)
        .and_then(|testing| testing.remove("TestDijkstraHardForkAtEpoch"))
        .map(|_| ())
        .ok_or_else(|| "TestDijkstraHardForkAtEpoch is absent".to_string())
}

/// Whether the chain is in the Dijkstra era at `tip`.
pub fn stepped(tip: &EpochTip) -> Result<bool, Stop> {
    if tip.era == AFTER {
        Ok(true)
    } else if tip.epoch <= LAST_EPOCH {
        Ok(false)
    } else {
        Err(Stop::Setup(format!(
            "the chain is in the {} era in epoch {}",
            tip.era, tip.epoch
        )))
    }
}

/// Compares the blocks pallas read with the tips cardano-cli gave across the
/// step.
pub fn compare(tips: &[EpochTip], blocks: &[Block]) -> Result<Vec<String>, Stop> {
    let last_before = tips.iter().rfind(|tip| tip.era == BEFORE);
    let first_after = tips.iter().find(|tip| tip.era == AFTER);
    let (Some(last_before), Some(first_after)) = (last_before, first_after) else {
        return Err(Stop::Setup(format!(
            "cardano-cli gave no tip on one side of the step: {tips:?}"
        )));
    };
    if last_before.epoch + 1 != first_after.epoch {
        return Err(Stop::Setup(format!(
            "cardano-cli gave no tip in the epoch before or after the step: {tips:?}"
        )));
    }

    let reference: BTreeMap<u64, _> = tips
        .iter()
        .map(|tip| (tip.tip.block, (&tip.tip, &tip.era)))
        .collect();
    let answer: BTreeMap<u64, _> = blocks
        .iter()
        .filter(|block| reference.contains_key(&block.tip.block))
        .map(|block| (block.tip.block, (&block.tip, &block.era)))
        .collect();
    let last = tips.iter().map(|tip| tip.tip.block).max();
    let mut checked = vec![same(
        &format!(
            "the number, hash, slot and era of {} blocks up to block {}",
            reference.len(),
            last.unwrap_or_default()
        ),
        &reference,
        &answer,
    )?];

    for pair in blocks.windows(2) {
        if pair[1].previous_hash.as_ref() != Some(&pair[0].tip.hash) {
            return Err(Stop::Gap(format!(
                "block {} names the previous block {:?}, not {}",
                pair[1].tip.block, pair[1].previous_hash, pair[0].tip.hash
            )));
        }
    }

    let first_slot = first_after.tip.slot - first_after.slot_in_epoch;
    let eras: Vec<_> = blocks
        .iter()
        .map(|block| {
            if block.tip.slot < first_slot {
                BEFORE
            } else {
                AFTER
            }
        })
        .collect();
    let before = eras.iter().filter(|era| **era == BEFORE).count();
    checked.push(same(
        &format!(
            "the era of {before} blocks before and {} blocks after the step",
            eras.len() - before
        ),
        &eras,
        &blocks.iter().map(|block| &block.era).collect::<Vec<_>>(),
    )?);

    let first = blocks
        .get(before)
        .ok_or_else(|| Stop::Gap("pallas read no Dijkstra block".to_string()))?;
    let step = format!(
        "the header hash of block {}, the first in the Dijkstra era",
        first.tip.block
    );
    checked.push(if first.tip == first_after.tip {
        step
    } else {
        format!(
            "{step}, as the previous hash in the blocks up to block {}",
            first_after.tip.block
        )
    });

    Ok(checked)
}

impl Chain {
    pub fn epoch_tip(&self) -> Result<EpochTip, Stop> {
        self.cli_json(&["dijkstra", "query", "tip"])
    }

    /// Builds a Conway transaction that proposes the hard fork to protocol 12.
    pub fn hard_fork_proposal(&self) -> Result<Signed, Stop> {
        let wallet = &self.wallets[2];
        let action = self.file("hard-fork.action");
        let deposit = self.protocol_parameters()?["govActionDeposit"]
            .as_u64()
            .ok_or("no govActionDeposit")
            .or_setup("reading the protocol parameters")?;
        let (input, lovelace) = self.largest_output(wallet)?;
        let change = lovelace
            .checked_sub(FEE + deposit)
            .ok_or("the wallet holds too little")
            .or_setup("paying the deposit of the hard fork action")?;

        self.cli(&[
            "conway",
            "governance",
            "action",
            "create-hardfork",
            "--testnet",
            "--governance-action-deposit",
            &deposit.to_string(),
            "--deposit-return-stake-verification-key-file",
            &self.stake_key_file.display().to_string(),
            "--anchor-url",
            "https://example.com",
            "--anchor-data-hash",
            &"0".repeat(64),
            "--protocol-major-version",
            "12",
            "--protocol-minor-version",
            "0",
            "--out-file",
            &action,
        ])?;
        // `transaction build` downloads the anchor and checks its hash.
        self.cli(&[
            "conway",
            "transaction",
            "build-raw",
            "--tx-in",
            &input,
            "--proposal-file",
            &action,
            "--fee",
            &FEE.to_string(),
            "--tx-out",
            &format!("{} {change}", wallet.address),
            "--out-file",
            &self.file("proposal.body"),
        ])?;

        self.sign(
            "conway",
            "proposal",
            &wallet.signing_key_file.display().to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tip(number: u64, slot: u64) -> Tip {
        Tip {
            block: number,
            hash: format!("hash {number}"),
            slot,
        }
    }

    fn epoch_tip(number: u64, slot: u64, era: &str) -> EpochTip {
        EpochTip {
            tip: tip(number, slot),
            era: era.into(),
            epoch: slot / 500,
            slot_in_epoch: slot % 500,
        }
    }

    /// Blocks 40 to 44, of which 42 is the first in the Dijkstra era.
    fn blocks() -> Vec<Block> {
        [
            (40, 968, BEFORE),
            (41, 994, BEFORE),
            (42, 1003, AFTER),
            (43, 1009, AFTER),
            (44, 1020, AFTER),
        ]
        .into_iter()
        .map(|(number, slot, era)| Block {
            tip: tip(number, slot),
            era: era.into(),
            previous_hash: Some(format!("hash {}", number - 1)),
        })
        .collect()
    }

    fn tips() -> Vec<EpochTip> {
        vec![
            epoch_tip(41, 994, BEFORE),
            epoch_tip(41, 994, BEFORE),
            epoch_tip(42, 1003, AFTER),
            epoch_tip(44, 1020, AFTER),
        ]
    }

    #[test]
    fn a_tip_of_cardano_cli_keeps_its_era_and_epoch() {
        let json = r#"{"block":44,"epoch":2,"era":"Dijkstra",
            "hash":"8a2b31d7722b4b88381a3faa5194f4f0377359b98ee971be637f86139bca923b",
            "slot":1020,"slotInEpoch":20,"slotsToEpochEnd":480,"syncProgress":"100.00"}"#;
        let tip: EpochTip = serde_json::from_str(json).unwrap();

        assert_eq!((tip.tip.block, tip.tip.slot), (44, 1020));
        assert_eq!((tip.epoch, tip.slot_in_epoch), (2, 20));
        assert_eq!(tip.era, "Dijkstra");
    }

    #[test]
    fn equal_blocks_name_the_first_dijkstra_block() {
        assert_eq!(
            compare(&tips(), &blocks()),
            Ok(vec![
                "the number, hash, slot and era of 3 blocks up to block 44".to_string(),
                "the era of 2 blocks before and 3 blocks after the step".to_string(),
                "the header hash of block 42, the first in the Dijkstra era".to_string(),
            ])
        );
    }

    #[test]
    fn a_first_dijkstra_block_between_two_tips_is_checked_by_the_next_blocks() {
        let mut tips = tips();
        tips.remove(2);

        assert_eq!(
            compare(&tips, &blocks()).unwrap()[2],
            "the header hash of block 42, the first in the Dijkstra era, as the previous hash \
             in the blocks up to block 44"
        );
    }

    #[test]
    fn a_wrong_hash_era_or_previous_hash_is_a_gap() {
        let changes: [fn(&mut Block); 3] = [
            |block| block.tip.hash = "another".into(),
            |block| block.era = BEFORE.into(),
            |block| block.previous_hash = None,
        ];

        for change in changes {
            let mut blocks = blocks();
            change(&mut blocks[2]);

            assert!(matches!(compare(&tips(), &blocks), Err(Stop::Gap(_))));
        }
    }

    #[test]
    fn a_wrong_era_between_two_tips_is_a_gap() {
        let mut tips = tips();
        tips.remove(2);
        let mut blocks = blocks();
        blocks[2].era = BEFORE.into();

        assert!(matches!(compare(&tips, &blocks), Err(Stop::Gap(_))));
    }

    #[test]
    fn a_block_pallas_did_not_read_is_a_gap() {
        let mut blocks = blocks();
        blocks.pop();

        assert!(matches!(compare(&tips(), &blocks), Err(Stop::Gap(_))));
    }

    #[test]
    fn tips_on_one_side_of_the_step_are_a_setup_failure() {
        for tips in [&tips()[..2], &tips()[2..]] {
            assert!(matches!(compare(tips, &blocks()), Err(Stop::Setup(_))));
        }
    }

    #[test]
    fn a_chain_that_does_not_step_is_a_setup_failure() {
        assert_eq!(stepped(&epoch_tip(41, 994, BEFORE)), Ok(false));
        assert_eq!(stepped(&epoch_tip(42, 1003, AFTER)), Ok(true));
        assert!(matches!(
            stepped(&epoch_tip(90, 2003, BEFORE)),
            Err(Stop::Setup(_))
        ));
    }

    #[test]
    fn the_configuration_starts_at_11_and_needs_no_votes() {
        let mut shelley = json!({"protocolParams": {"protocolVersion": {"major": 12, "minor": 0}}});
        let mut conway = json!({
            "committee": {"members": {"a": 1}, "threshold": 0.5},
            "committeeMinSize": 1,
            "poolVotingThresholds": {"hardForkInitiation": 0.5, "motionNoConfidence": 0.5},
            "dRepVotingThresholds": {"hardForkInitiation": 0.5},
        });
        let mut configuration = json!({"Configuration": {"Testing": {
            "ExperimentalHardForksEnabled": true,
            "TestDijkstraHardForkAtEpoch": 0,
        }}});

        start_at_11(&mut shelley).unwrap();
        need_no_votes(&mut conway).unwrap();
        remove_dijkstra_at_epoch(&mut configuration).unwrap();

        assert_eq!(shelley["protocolParams"]["protocolVersion"]["major"], 11);
        assert_eq!(
            conway,
            json!({
                "committee": {"members": {}, "threshold": 0},
                "committeeMinSize": 0,
                "poolVotingThresholds": {"hardForkInitiation": 0, "motionNoConfidence": 0.5},
                "dRepVotingThresholds": {"hardForkInitiation": 0},
            })
        );
        assert_eq!(
            configuration["Configuration"]["Testing"],
            json!({"ExperimentalHardForksEnabled": true})
        );
    }

    #[test]
    fn a_configuration_without_the_changed_entries_is_refused() {
        for change in [start_at_11, need_no_votes, remove_dijkstra_at_epoch] {
            assert!(change(&mut json!({})).is_err());
        }
    }
}
