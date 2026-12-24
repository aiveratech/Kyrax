//! # kyrax-consensus::sim
//!
//! Deterministic multi-round consensus simulation harness for Phase 4 adversarial testing.
//! Exercises `ConsensusRoundState`, locked-block enforcement, validator dropouts,
//! and equivocation evidence collection without requiring live network sockets.

use crate::{ConsensusError, ConsensusRoundState, ConsensusVote, QuorumModel, VotePhase};
use kyrax_types::{Address, BlockHeight, Hash256, Round};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimulationOutcome {
    pub height: BlockHeight,
    pub final_round: Round,
    pub finalized_hash: Option<Hash256>,
    pub equivocation_evidence_count: usize,
    pub rejected_votes: usize,
    pub safety_invariant_held: bool,
}

/// Runs a deterministic simulation for a single height with configurable
/// offline count and optional Byzantine equivocation injection.
pub fn run_height_simulation(
    model: &QuorumModel,
    height: BlockHeight,
    round: Round,
    honest_block: Hash256,
    conflicting_block: Hash256,
    offline_count: usize,
    byzantine_count: usize,
) -> Result<SimulationOutcome, ConsensusError> {
    let mut state = ConsensusRoundState::new(height, round);
    let total = model.validators.len();
    if total == 0 {
        return Err(ConsensusError::EmptyValidatorSet);
    }

    let mut rejected_votes = 0usize;
    let online_end = total.saturating_sub(offline_count);
    let byz_end = byzantine_count.min(online_end);

    // Phase sequence: Prepare -> PreCommit -> Commit
    for phase in [VotePhase::Prepare, VotePhase::PreCommit, VotePhase::Commit] {
        // Honest validators vote for `honest_block`
        for idx in byz_end..online_end {
            let voter: Address = model.validators[idx].address;
            if state
                .record_vote(
                    model,
                    ConsensusVote {
                        height,
                        round,
                        phase,
                        block_hash: honest_block,
                        voter,
                    },
                )
                .is_err()
            {
                rejected_votes += 1;
            }
        }

        // Byzantine validators attempt equivocation (first conflicting, then honest)
        for idx in 0..byz_end {
            let voter: Address = model.validators[idx].address;
            let _ = state.record_vote(
                model,
                ConsensusVote {
                    height,
                    round,
                    phase,
                    block_hash: conflicting_block,
                    voter,
                },
            );
            if state
                .record_vote(
                    model,
                    ConsensusVote {
                        height,
                        round,
                        phase,
                        block_hash: honest_block,
                        voter,
                    },
                )
                .is_err()
            {
                rejected_votes += 1;
            }
        }
    }

    let safety_invariant_held = state.finalized_hash != Some(conflicting_block);

    Ok(SimulationOutcome {
        height,
        final_round: round,
        finalized_hash: state.finalized_hash,
        equivocation_evidence_count: state.evidence.len(),
        rejected_votes,
        safety_invariant_held,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ValidatorInfo;

    fn make_validators(count: usize) -> QuorumModel {
        QuorumModel {
            validators: (0..count)
                .map(|i| ValidatorInfo {
                    address: Address::from_bytes([(i + 1) as u8; 32]),
                    voting_power: 1,
                    active: true,
                })
                .collect(),
        }
    }

    #[test]
    fn finalizes_safely_with_one_byzantine_in_four_node_set() {
        let model = make_validators(4);
        let good = Hash256::from_bytes([0x10; 32]);
        let bad = Hash256::from_bytes([0x99; 32]);
        let out = run_height_simulation(&model, 1, 0, good, bad, 0, 1).unwrap();
        assert_eq!(out.finalized_hash, Some(good));
        assert!(out.safety_invariant_held);
        assert!(out.equivocation_evidence_count >= 1);
    }

    #[test]
    fn halts_finality_without_fork_when_quorum_cannot_be_reached() {
        let model = make_validators(6);
        let good = Hash256::from_bytes([0x10; 32]);
        let bad = Hash256::from_bytes([0x99; 32]);
        // 3 offline out of 6 leaves only 3 online (< quorum 5)
        let out = run_height_simulation(&model, 2, 0, good, bad, 3, 0).unwrap();
        assert_eq!(out.finalized_hash, None);
        assert!(out.safety_invariant_held);
    }
}
