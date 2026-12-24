//! # kyrax-validator
//!
//! Validator lifecycle and duty orchestration boundary.
//! Enforces strict isolation of signing keys: keys are never logged or exposed over RPC.
//! All consensus votes are signed with domain separation and bound to `(chain_id, height,
//! round, phase, block_hash)` to prevent cross-chain and cross-phase replay attacks.
//!
//! NOTE: `SigningWatermark` is currently in-memory only; crash-safe WAL persistence is
//! tracked under `KYRAX-AUD-003` in `KYRAX_CONSENSUS_SECURITY_AUDIT.md`.

use kyrax_consensus::{ConsensusVote, SignedConsensusVote, VotePhase};
use kyrax_cryptography::KeyPair;
use kyrax_types::{Address, BlockHeight, ChainId, Hash256, Round};
use thiserror::Error;

/// Operational status of a local validator instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidatorStatus {
    Inactive,
    ResearchStandby,
    ActiveSimulating,
    HaltedEquivocationGuard,
}

/// High-watermark state preventing accidental double signing or phase rollback within a session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SigningWatermark {
    pub last_height: BlockHeight,
    pub last_round: Round,
    pub last_phase: Option<VotePhase>,
    pub last_signed_hash: Option<Hash256>,
}

impl SigningWatermark {
    pub fn check_and_advance(
        &mut self,
        height: BlockHeight,
        round: Round,
        phase: VotePhase,
        block_hash: Hash256,
    ) -> Result<(), ValidatorError> {
        if height < self.last_height || (height == self.last_height && round < self.last_round) {
            return Err(ValidatorError::RollbackAttempt);
        }
        if height == self.last_height && round == self.last_round {
            if self.last_signed_hash.is_some_and(|prev| prev != block_hash) {
                return Err(ValidatorError::DoubleSignPrevented);
            }
            if self.last_phase.is_some_and(|prev| phase < prev) {
                return Err(ValidatorError::PhaseRollbackAttempt);
            }
        }
        self.last_height = height;
        self.last_round = round;
        self.last_phase = Some(phase);
        self.last_signed_hash = Some(block_hash);
        Ok(())
    }
}

/// Lightweight local validator shell bound to a specific `ChainId`.
pub struct ValidatorNode {
    chain_id: ChainId,
    keypair: KeyPair,
    pub status: ValidatorStatus,
    watermark: SigningWatermark,
}

impl ValidatorNode {
    pub fn new_ephemeral(chain_id: ChainId) -> Self {
        Self {
            chain_id,
            keypair: KeyPair::generate(),
            status: ValidatorStatus::ResearchStandby,
            watermark: SigningWatermark::default(),
        }
    }

    pub fn address(&self) -> Address {
        self.keypair.public_key().derive_address()
    }

    pub fn chain_id(&self) -> &ChainId {
        &self.chain_id
    }

    /// Safely signs a domain-separated, context-bound `SignedConsensusVote` after
    /// verifying high-watermark monotonicity (`height`, `round`, `phase`, `block_hash`).
    pub fn safe_sign_vote(
        &mut self,
        height: BlockHeight,
        round: Round,
        phase: VotePhase,
        block_hash: Hash256,
    ) -> Result<SignedConsensusVote, ValidatorError> {
        self.watermark
            .check_and_advance(height, round, phase, block_hash)?;
        let vote = ConsensusVote {
            chain_id: self.chain_id.clone(),
            height,
            round,
            phase,
            block_hash,
            voter: self.address(),
        };
        SignedConsensusVote::sign_with(vote, &self.keypair)
            .map_err(|e| ValidatorError::SigningError(e.to_string()))
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ValidatorError {
    #[error("refusing to sign for a past height or round")]
    RollbackAttempt,
    #[error("refusing to regress signing phase within the same height and round")]
    PhaseRollbackAttempt,
    #[error("double-signing attempt prevented by local high-watermark guard")]
    DoubleSignPrevented,
    #[error("consensus vote signing failed: {0}")]
    SigningError(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_chain_id() -> ChainId {
        ChainId::new("kyrax-local-devnet-0").unwrap()
    }

    #[test]
    fn high_watermark_prevents_double_signing_and_phase_rollback() {
        let chain_id = test_chain_id();
        let mut node = ValidatorNode::new_ephemeral(chain_id.clone());
        let h1 = Hash256::from_bytes([1u8; 32]);
        let h2 = Hash256::from_bytes([2u8; 32]);

        let prepare = node.safe_sign_vote(5, 0, VotePhase::Prepare, h1).unwrap();
        assert!(prepare.verify(&chain_id).is_ok());

        // Different hash at same (height, round) blocked
        assert_eq!(
            node.safe_sign_vote(5, 0, VotePhase::PreCommit, h2).err(),
            Some(ValidatorError::DoubleSignPrevented)
        );

        // Advancing phase with same hash succeeds and yields a distinct signature
        let precommit = node.safe_sign_vote(5, 0, VotePhase::PreCommit, h1).unwrap();
        assert!(precommit.verify(&chain_id).is_ok());
        assert_ne!(
            prepare.signature.0.as_slice(),
            precommit.signature.0.as_slice()
        );

        // Regressing phase at same (height, round) blocked
        assert_eq!(
            node.safe_sign_vote(5, 0, VotePhase::Prepare, h1).err(),
            Some(ValidatorError::PhaseRollbackAttempt)
        );
    }

    #[test]
    fn signatures_are_bound_to_height_round_and_chain_id() {
        let h = Hash256::from_bytes([0x42; 32]);
        let mut node = ValidatorNode::new_ephemeral(test_chain_id());
        let v_h5 = node.safe_sign_vote(5, 0, VotePhase::Prepare, h).unwrap();
        let v_h6 = node.safe_sign_vote(6, 0, VotePhase::Prepare, h).unwrap();
        assert_ne!(v_h5.signature.0.as_slice(), v_h6.signature.0.as_slice());

        let wrong_chain = ChainId::new("kyrax-other-net").unwrap();
        assert!(v_h5.verify(&wrong_chain).is_err());
    }
}
