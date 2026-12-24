//! # kyrax-consensus::sim
//!
//! Deterministic multi-phase consensus simulation harness for adversarial testing.
//! Exercises `ConsensusRoundState` with real Ed25519-signed votes, strict phase transitions,
//! validator dropouts, and verifiable equivocation evidence collection without live sockets.

use crate::{
    ConsensusError, ConsensusRoundState, ConsensusVote, QuorumModel, SignedConsensusVote, VotePhase,
};
use kyrax_cryptography::KeyPair;
use kyrax_types::{BlockHeight, ChainId, Hash256, Round};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimulationOutcome {
    pub height: BlockHeight,
    pub final_round: Round,
    pub finalized_hash: Option<Hash256>,
    pub equivocation_evidence_count: usize,
    pub rejected_votes: usize,
    pub safety_invariant_held: bool,
}

/// Runs a deterministic simulation for a single height with real Ed25519-signed votes,
/// configurable offline count, and optional Byzantine equivocation injection.
#[allow(clippy::too_many_arguments)]
pub fn run_height_simulation(
    chain_id: &ChainId,
    model: &QuorumModel,
    validator_keys: &[KeyPair],
    height: BlockHeight,
    round: Round,
    honest_block: Hash256,
    conflicting_block: Hash256,
    offline_count: usize,
    byzantine_count: usize,
) -> Result<SimulationOutcome, ConsensusError> {
    let total = validator_keys.len();
    if total == 0 {
        return Err(ConsensusError::EmptyValidatorSet);
    }

    let mut state = ConsensusRoundState::new(chain_id.clone(), height, round);
    let mut rejected_votes = 0usize;
    let online_end = total.saturating_sub(offline_count);
    let byz_end = byzantine_count.min(online_end);

    // Phase sequence: Prepare -> PreCommit -> Commit
    for phase in [VotePhase::Prepare, VotePhase::PreCommit, VotePhase::Commit] {
        // Byzantine validators attempt equivocation FIRST (first conflicting, then honest)
        // to exercise first-vote poisoning, verifiable evidence recording, and tally exclusion.
        for kp in &validator_keys[0..byz_end] {
            let voter = kp.public_key().derive_address();
            let bad = SignedConsensusVote::sign_with(
                ConsensusVote {
                    chain_id: chain_id.clone(),
                    height,
                    round,
                    phase,
                    block_hash: conflicting_block,
                    voter,
                },
                kp,
            )?;
            if state.record_vote(model, bad).is_err() {
                rejected_votes += 1;
            }
            let good = SignedConsensusVote::sign_with(
                ConsensusVote {
                    chain_id: chain_id.clone(),
                    height,
                    round,
                    phase,
                    block_hash: honest_block,
                    voter,
                },
                kp,
            )?;
            if state.record_vote(model, good).is_err() {
                rejected_votes += 1;
            }
        }

        // Honest validators sign and vote for `honest_block`
        for kp in &validator_keys[byz_end..online_end] {
            let signed = SignedConsensusVote::sign_with(
                ConsensusVote {
                    chain_id: chain_id.clone(),
                    height,
                    round,
                    phase,
                    block_hash: honest_block,
                    voter: kp.public_key().derive_address(),
                },
                kp,
            )?;
            if state.record_vote(model, signed).is_err() {
                rejected_votes += 1;
            }
        }
    }

    let safety_invariant_held = state.finalized_hash != Some(conflicting_block);

    Ok(SimulationOutcome {
        height,
        final_round: round,
        finalized_hash: state.finalized_hash,
        equivocation_evidence_count: state.evidence_count(),
        rejected_votes,
        safety_invariant_held,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ValidatorInfo;

    fn make_validators(count: usize) -> (QuorumModel, Vec<KeyPair>) {
        let keys: Vec<KeyPair> = (0..count).map(|_| KeyPair::generate()).collect();
        let infos = keys
            .iter()
            .map(|kp| ValidatorInfo {
                address: kp.public_key().derive_address(),
                voting_power: 1,
                active: true,
            })
            .collect();
        (QuorumModel::new(infos).unwrap(), keys)
    }

    #[test]
    fn finalizes_safely_with_one_byzantine_in_four_node_set() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let (model, keys) = make_validators(4);
        let good = Hash256::from_bytes([0x10; 32]);
        let bad = Hash256::from_bytes([0x99; 32]);
        let out = run_height_simulation(&chain_id, &model, &keys, 1, 0, good, bad, 0, 1).unwrap();
        assert_eq!(out.finalized_hash, Some(good));
        assert!(out.safety_invariant_held);
        assert!(out.equivocation_evidence_count >= 1);
    }

    #[test]
    fn halts_finality_without_fork_when_quorum_cannot_be_reached() {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let (model, keys) = make_validators(6);
        let good = Hash256::from_bytes([0x10; 32]);
        let bad = Hash256::from_bytes([0x99; 32]);
        // 3 offline out of 6 leaves only 3 online (< quorum 5)
        let out = run_height_simulation(&chain_id, &model, &keys, 2, 0, good, bad, 3, 0).unwrap();
        assert_eq!(out.finalized_hash, None);
        assert!(out.safety_invariant_held);
    }
}
