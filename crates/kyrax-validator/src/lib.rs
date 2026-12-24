//! # kyrax-validator
//!
//! Validator lifecycle and duty orchestration boundary.
//! Enforces strict isolation of signing keys: keys are never logged or exposed over RPC.
//! All consensus votes are signed with domain separation and bound to `(chain_id, height,
//! round, phase, block_hash)` to prevent cross-chain and cross-phase replay attacks.
//!
//! Phase C hardening adds `write-before-sign` persistence helpers for `SigningWatermark`
//! using `StorageBackend` (`StorageNamespace::ValidatorState`).

use kyrax_consensus::{ConsensusVote, SignedConsensusVote, VotePhase};
use kyrax_cryptography::KeyPair;
use kyrax_storage::{BatchOp, StorageBackend, StorageNamespace, VALIDATOR_WATERMARK_KEY};
use kyrax_types::{Address, BlockHeight, ChainId, Hash256, Round};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Operational status of a local validator instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidatorStatus {
    Inactive,
    ResearchStandby,
    ActiveSimulating,
    HaltedEquivocationGuard,
}

/// High-watermark state preventing accidental double signing or phase rollback.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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

    /// Serializes and atomically commits this watermark into `StorageNamespace::ValidatorState`.
    pub fn save_to_store(&self, store: &mut dyn StorageBackend) -> Result<(), ValidatorError> {
        let bytes = bincode::serialize(self)
            .map_err(|e| ValidatorError::PersistenceError(e.to_string()))?;
        store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::ValidatorState,
                key: VALIDATOR_WATERMARK_KEY.to_vec(),
                value: bytes,
            }])
            .map_err(|e| ValidatorError::PersistenceError(e.to_string()))
    }

    /// Loads watermark from storage, failing closed on corruption.
    /// Returns `SigningWatermark::default()` only if no watermark record exists yet.
    pub fn load_from_store(store: &dyn StorageBackend) -> Result<Self, ValidatorError> {
        match store
            .get(StorageNamespace::ValidatorState, VALIDATOR_WATERMARK_KEY)
            .map_err(|e| ValidatorError::PersistenceError(e.to_string()))?
        {
            Some(bytes) => bincode::deserialize(&bytes)
                .map_err(|e| ValidatorError::PersistenceError(e.to_string())),
            None => Ok(Self::default()),
        }
    }
}

/// Local validator signing shell bound to a specific `ChainId`.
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

    /// Restores validator identity with durable high-watermark state from storage.
    pub fn from_keypair_and_store(
        chain_id: ChainId,
        keypair: KeyPair,
        store: &dyn StorageBackend,
    ) -> Result<Self, ValidatorError> {
        let watermark = SigningWatermark::load_from_store(store)?;
        Ok(Self {
            chain_id,
            keypair,
            status: ValidatorStatus::ResearchStandby,
            watermark,
        })
    }

    pub fn address(&self) -> Address {
        self.keypair.public_key().derive_address()
    }

    pub fn chain_id(&self) -> &ChainId {
        &self.chain_id
    }

    pub fn watermark(&self) -> SigningWatermark {
        self.watermark
    }

    /// Reloads the durable watermark from storage (fail-closed on corruption).
    pub fn restore_watermark(&mut self, store: &dyn StorageBackend) -> Result<(), ValidatorError> {
        self.watermark = SigningWatermark::load_from_store(store)?;
        Ok(())
    }

    /// Safely signs a domain-separated, context-bound `SignedConsensusVote` using
    /// in-memory watermark verification (for ephemeral simulations and unit tests).
    pub fn safe_sign_vote(
        &mut self,
        height: BlockHeight,
        round: Round,
        phase: VotePhase,
        block_hash: Hash256,
    ) -> Result<SignedConsensusVote, ValidatorError> {
        let mut candidate = self.watermark;
        candidate.check_and_advance(height, round, phase, block_hash)?;
        let vote = ConsensusVote {
            chain_id: self.chain_id.clone(),
            height,
            round,
            phase,
            block_hash,
            voter: self.address(),
        };
        let signed = SignedConsensusVote::sign_with(vote, &self.keypair)
            .map_err(|e| ValidatorError::SigningError(e.to_string()))?;
        self.watermark = candidate;
        Ok(signed)
    }

    /// Enforces strict **write-before-sign** durability:
    /// advances a staged watermark, persists it to `store`, and ONLY AFTER successful
    /// durability commit updates in-memory state and produces the Ed25519 signature.
    pub fn safe_sign_vote_persistent(
        &mut self,
        store: &mut dyn StorageBackend,
        height: BlockHeight,
        round: Round,
        phase: VotePhase,
        block_hash: Hash256,
    ) -> Result<SignedConsensusVote, ValidatorError> {
        let mut candidate = self.watermark;
        candidate.check_and_advance(height, round, phase, block_hash)?;
        // Fail closed before signing if durable persistence fails
        candidate.save_to_store(store)?;
        let vote = ConsensusVote {
            chain_id: self.chain_id.clone(),
            height,
            round,
            phase,
            block_hash,
            voter: self.address(),
        };
        let signed = SignedConsensusVote::sign_with(vote, &self.keypair)
            .map_err(|e| ValidatorError::SigningError(e.to_string()))?;
        self.watermark = candidate;
        Ok(signed)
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
    #[error("durable watermark persistence failed: {0}")]
    PersistenceError(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyrax_storage::{AtomicFileStorage, StorageError};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct FailingStorage;
    impl StorageBackend for FailingStorage {
        fn get(&self, _ns: StorageNamespace, _key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
            Ok(None)
        }

        fn apply_batch(&mut self, _ops: Vec<BatchOp>) -> Result<(), StorageError> {
            Err(StorageError::Io("simulated disk failure".into()))
        }
    }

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

        assert_eq!(
            node.safe_sign_vote(5, 0, VotePhase::PreCommit, h2).err(),
            Some(ValidatorError::DoubleSignPrevented)
        );

        let precommit = node.safe_sign_vote(5, 0, VotePhase::PreCommit, h1).unwrap();
        assert!(precommit.verify(&chain_id).is_ok());
        assert_ne!(
            prepare.signature.0.as_slice(),
            precommit.signature.0.as_slice()
        );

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

    #[test]
    fn persistent_watermark_survives_restart_and_blocks_double_sign() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("kyrax_val_wm_{nanos}.stg"));
        let chain_id = test_chain_id();
        let h1 = Hash256::from_bytes([0x11; 32]);
        let h2 = Hash256::from_bytes([0x22; 32]);

        // Initial session signs Prepare(10, 1, h1) persistently
        {
            let mut store = AtomicFileStorage::open(&path).unwrap();
            let mut node = ValidatorNode::from_keypair_and_store(
                chain_id.clone(),
                KeyPair::generate(),
                &store,
            )
            .unwrap();
            let signed = node
                .safe_sign_vote_persistent(&mut store, 10, 1, VotePhase::Prepare, h1)
                .unwrap();
            assert!(signed.verify(&chain_id).is_ok());
        }

        // Simulated restart with reopened storage MUST restore watermark and block conflicts
        {
            let mut reopened = AtomicFileStorage::open(&path).unwrap();
            let mut restarted = ValidatorNode::from_keypair_and_store(
                chain_id.clone(),
                KeyPair::generate(),
                &reopened,
            )
            .unwrap();
            assert_eq!(restarted.watermark().last_height, 10);
            assert_eq!(restarted.watermark().last_round, 1);
            assert_eq!(restarted.watermark().last_phase, Some(VotePhase::Prepare));

            // Double-signing conflicting hash blocked after restart
            assert_eq!(
                restarted
                    .safe_sign_vote_persistent(&mut reopened, 10, 1, VotePhase::PreCommit, h2)
                    .err(),
                Some(ValidatorError::DoubleSignPrevented)
            );
            // Rollback to lower round blocked after restart
            assert_eq!(
                restarted
                    .safe_sign_vote_persistent(&mut reopened, 10, 0, VotePhase::Prepare, h1)
                    .err(),
                Some(ValidatorError::RollbackAttempt)
            );
            // Advancing phase for same hash succeeds after restart
            assert!(restarted
                .safe_sign_vote_persistent(&mut reopened, 10, 1, VotePhase::PreCommit, h1)
                .is_ok());
        }

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn write_before_sign_aborts_without_advancing_watermark_on_io_failure() {
        let mut store = FailingStorage;
        let mut node = ValidatorNode::new_ephemeral(test_chain_id());
        let h1 = Hash256::from_bytes([0xaa; 32]);

        let err = node
            .safe_sign_vote_persistent(&mut store, 12, 0, VotePhase::Prepare, h1)
            .err();
        assert!(matches!(err, Some(ValidatorError::PersistenceError(_))));
        assert_eq!(node.watermark(), SigningWatermark::default());
    }
}
