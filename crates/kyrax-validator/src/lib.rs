//! # kyrax-validator
//!
//! Validator lifecycle, pluggable key management (`KeyManager`), and duty orchestration boundary.
//! Enforces strict isolation of signing keys: keys are never logged or exposed over RPC.
//! All consensus votes are signed with domain separation and bound to `(chain_id, height,
//! round, phase, block_hash)` to prevent cross-chain and cross-phase replay attacks.
//!
//! Phase C hardening adds `write-before-sign` persistence helpers for `SigningWatermark`
//! tied directly to `KeyManager` (`FileKeyManager` for local devnet, `ExternalHsmKeyManager`
//! for production HSM/KMS integration).

pub mod key_manager;

pub use key_manager::{
    EphemeralKeyManager, ExternalHsmKeyManager, FileKeyManager, HsmConfig, HsmProvider,
    KeyBackendKind, KeyManager,
};

use bincode::Options;
use kyrax_consensus::{
    select_highest_qc, BlockProposal, ConsensusVote, HeightConsensusState, NewViewMessage,
    QuorumCertificate, QuorumModel, SignedConsensusVote, SignedNewView, SignedProposal,
    SignedViewChange, ViewChangeMessage, VotePhase,
};
use kyrax_cryptography::KeyPair;
use kyrax_storage::{
    BatchOp, StorageBackend, StorageNamespace, CONSENSUS_HEIGHT_STATE_KEY, VALIDATOR_WATERMARK_KEY,
};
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
            Some(bytes) => bincode::DefaultOptions::new()
                .with_fixint_encoding()
                .with_limit(MAX_WATERMARK_BYTES)
                .deserialize(&bytes)
                .map_err(|e| ValidatorError::PersistenceError(e.to_string())),
            None => Ok(Self::default()),
        }
    }
}

const MAX_WATERMARK_BYTES: u64 = 4096;

/// Local validator signing shell bound to a `ChainId`, pluggable `KeyManager`,
/// and durable `SigningWatermark`.
pub struct ValidatorNode {
    chain_id: ChainId,
    key_manager: Box<dyn KeyManager>,
    pub status: ValidatorStatus,
    watermark: SigningWatermark,
}

impl ValidatorNode {
    pub fn new_ephemeral(chain_id: ChainId) -> Self {
        Self {
            chain_id,
            key_manager: Box::new(EphemeralKeyManager::generate()),
            status: ValidatorStatus::ResearchStandby,
            watermark: SigningWatermark::default(),
        }
    }

    /// Restores validator identity with a pluggable `KeyManager` and durable watermark.
    pub fn from_key_manager_and_store(
        chain_id: ChainId,
        key_manager: Box<dyn KeyManager>,
        store: &dyn StorageBackend,
    ) -> Result<Self, ValidatorError> {
        let watermark = SigningWatermark::load_from_store(store)?;
        Ok(Self {
            chain_id,
            key_manager,
            status: ValidatorStatus::ResearchStandby,
            watermark,
        })
    }

    /// Convenience constructor wrapping an explicit `KeyPair` into `EphemeralKeyManager`.
    pub fn from_keypair_and_store(
        chain_id: ChainId,
        keypair: KeyPair,
        store: &dyn StorageBackend,
    ) -> Result<Self, ValidatorError> {
        Self::from_key_manager_and_store(
            chain_id,
            Box::new(EphemeralKeyManager::from_keypair(keypair)),
            store,
        )
    }

    pub fn address(&self) -> Address {
        self.key_manager.address()
    }

    pub fn chain_id(&self) -> &ChainId {
        &self.chain_id
    }

    pub fn key_backend_kind(&self) -> KeyBackendKind {
        self.key_manager.backend_kind()
    }

    pub fn watermark(&self) -> SigningWatermark {
        self.watermark
    }

    /// Reloads the durable watermark from storage (fail-closed on corruption).
    pub fn restore_watermark(&mut self, store: &dyn StorageBackend) -> Result<(), ValidatorError> {
        self.watermark = SigningWatermark::load_from_store(store)?;
        Ok(())
    }

    fn build_and_sign_vote(
        &self,
        height: BlockHeight,
        round: Round,
        phase: VotePhase,
        block_hash: Hash256,
    ) -> Result<SignedConsensusVote, ValidatorError> {
        let vote = ConsensusVote {
            chain_id: self.chain_id.clone(),
            height,
            round,
            phase,
            block_hash,
            voter: self.key_manager.address(),
        };
        let digest = vote
            .signing_digest()
            .map_err(|e| ValidatorError::SigningError(e.to_string()))?;
        let signature = self.key_manager.sign_digest(digest.as_bytes())?;
        let signed = SignedConsensusVote {
            vote,
            voter_public_key: self.key_manager.public_key(),
            signature,
        };
        signed
            .verify(&self.chain_id)
            .map_err(|e| ValidatorError::SigningError(e.to_string()))?;
        Ok(signed)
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
        let signed = self.build_and_sign_vote(height, round, phase, block_hash)?;
        self.watermark = candidate;
        Ok(signed)
    }

    /// Enforces strict **write-before-sign** durability:
    /// advances a staged watermark, persists it to `store`, and ONLY AFTER successful
    /// durability commit asks `KeyManager` to sign and updates in-memory watermark.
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
        candidate.save_to_store(store)?;
        let signed = self.build_and_sign_vote(height, round, phase, block_hash)?;
        self.watermark = candidate;
        Ok(signed)
    }

    /// Prepares a write-before-sign vote without persisting or mutating the local watermark.
    /// The caller must persist the returned candidate watermark and the consensus snapshot
    /// in one atomic batch, then install the watermark with `install_signing_watermark`.
    pub fn prepare_safe_sign_vote(
        &mut self,
        height: BlockHeight,
        round: Round,
        phase: VotePhase,
        block_hash: Hash256,
    ) -> Result<(SignedConsensusVote, SigningWatermark), ValidatorError> {
        let mut candidate = self.watermark;
        candidate.check_and_advance(height, round, phase, block_hash)?;
        let signed = self.build_and_sign_vote(height, round, phase, block_hash)?;
        Ok((signed, candidate))
    }

    /// Installs a previously durable staged signing watermark into local state.
    pub fn install_signing_watermark(&mut self, candidate: SigningWatermark) {
        self.watermark = candidate;
    }

    /// Signs a `BlockProposal` via `KeyManager` without exposing raw private key material.
    pub fn sign_proposal(
        &self,
        height: BlockHeight,
        round: Round,
        block_hash: Hash256,
        justification_qc: Option<QuorumCertificate>,
    ) -> Result<SignedProposal, ValidatorError> {
        let proposal = BlockProposal {
            chain_id: self.chain_id.clone(),
            height,
            round,
            block_hash,
            proposer: self.key_manager.address(),
            justification_qc,
        };
        let digest = proposal
            .signing_digest()
            .map_err(|e| ValidatorError::SigningError(e.to_string()))?;
        let signature = self.key_manager.sign_digest(digest.as_bytes())?;
        Ok(SignedProposal {
            proposal,
            proposer_public_key: self.key_manager.public_key(),
            signature,
        })
    }

    /// Signs a `ViewChangeMessage` via `KeyManager`.
    pub fn sign_view_change(
        &self,
        height: BlockHeight,
        new_round: Round,
        highest_qc: Option<QuorumCertificate>,
    ) -> Result<SignedViewChange, ValidatorError> {
        let message = ViewChangeMessage {
            chain_id: self.chain_id.clone(),
            height,
            new_round,
            highest_qc,
            sender: self.key_manager.address(),
        };
        let digest = message
            .signing_digest()
            .map_err(|e| ValidatorError::SigningError(e.to_string()))?;
        let signature = self.key_manager.sign_digest(digest.as_bytes())?;
        Ok(SignedViewChange {
            message,
            sender_public_key: self.key_manager.public_key(),
            signature,
        })
    }

    /// Aggregates verified `ViewChange` quorum and signs a `NewViewMessage` via `KeyManager`.
    pub fn build_and_sign_new_view(
        &self,
        height: BlockHeight,
        new_round: Round,
        view_changes: Vec<SignedViewChange>,
        model: &QuorumModel,
    ) -> Result<SignedNewView, ValidatorError> {
        let selected_qc =
            select_highest_qc(&self.chain_id, height, new_round, &view_changes, model)
                .map_err(|e| ValidatorError::SigningError(e.to_string()))?;
        let message = NewViewMessage {
            chain_id: self.chain_id.clone(),
            height,
            new_round,
            proposer: self.key_manager.address(),
            selected_qc,
            view_changes,
        };
        let digest = message
            .signing_digest()
            .map_err(|e| ValidatorError::SigningError(e.to_string()))?;
        let signature = self.key_manager.sign_digest(digest.as_bytes())?;
        let signed = SignedNewView {
            message,
            proposer_public_key: self.key_manager.public_key(),
            signature,
        };
        signed
            .verify(&self.chain_id, model)
            .map_err(|e| ValidatorError::SigningError(e.to_string()))?;
        Ok(signed)
    }

    /// Atomically persists the current `HeightConsensusState` snapshot to `store`.
    pub fn save_height_state(
        store: &mut dyn StorageBackend,
        state: &HeightConsensusState,
    ) -> Result<(), ValidatorError> {
        let bytes = state
            .to_bytes()
            .map_err(|e| ValidatorError::PersistenceError(e.to_string()))?;
        store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::ValidatorState,
                key: CONSENSUS_HEIGHT_STATE_KEY.to_vec(),
                value: bytes,
            }])
            .map_err(|e| ValidatorError::PersistenceError(e.to_string()))
    }

    /// Loads persisted `HeightConsensusState` from `store` (fail-closed on corruption).
    pub fn load_height_state(
        store: &dyn StorageBackend,
    ) -> Result<Option<HeightConsensusState>, ValidatorError> {
        match store
            .get(StorageNamespace::ValidatorState, CONSENSUS_HEIGHT_STATE_KEY)
            .map_err(|e| ValidatorError::PersistenceError(e.to_string()))?
        {
            Some(bytes) => HeightConsensusState::from_bytes(&bytes)
                .map(Some)
                .map_err(|e| ValidatorError::PersistenceError(e.to_string())),
            None => Ok(None),
        }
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
    #[error("key manager I/O or operational error: {0}")]
    KeyManagerError(String),
    #[error("key file permissions are insecure ({0:#o}); expected 0o600")]
    InsecureKeyPermissions(u32),
    #[error("validator key file failed magic or SHA-256 integrity verification")]
    KeyFileCorrupted,
    #[error("external HSM/KMS signer is not properly configured")]
    HsmNotConfigured,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyrax_storage::{AtomicFileStorage, InMemoryStorage, StorageError};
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
    fn persistent_file_key_and_watermark_survive_restart_and_block_double_sign() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("kyrax_val_persist_{nanos}"));
        let store_path = dir.join("node.stg");
        let key_path = dir.join("validator.key");
        let chain_id = test_chain_id();
        let h1 = Hash256::from_bytes([0x11; 32]);
        let h2 = Hash256::from_bytes([0x22; 32]);

        let first_addr = {
            let mut store = AtomicFileStorage::open(&store_path).unwrap();
            let km = FileKeyManager::load_or_create(&key_path).unwrap();
            let mut node =
                ValidatorNode::from_key_manager_and_store(chain_id.clone(), Box::new(km), &store)
                    .unwrap();
            let addr = node.address();
            let signed = node
                .safe_sign_vote_persistent(&mut store, 10, 1, VotePhase::Prepare, h1)
                .unwrap();
            assert!(signed.verify(&chain_id).is_ok());
            addr
        };

        {
            let mut reopened = AtomicFileStorage::open(&store_path).unwrap();
            let km = FileKeyManager::load(&key_path).unwrap();
            let mut restarted = ValidatorNode::from_key_manager_and_store(
                chain_id.clone(),
                Box::new(km),
                &reopened,
            )
            .unwrap();
            assert_eq!(restarted.address(), first_addr);
            assert_eq!(restarted.key_backend_kind(), KeyBackendKind::DevnetFile);
            assert_eq!(restarted.watermark().last_height, 10);
            assert_eq!(restarted.watermark().last_round, 1);
            assert_eq!(restarted.watermark().last_phase, Some(VotePhase::Prepare));

            assert_eq!(
                restarted
                    .safe_sign_vote_persistent(&mut reopened, 10, 1, VotePhase::PreCommit, h2)
                    .err(),
                Some(ValidatorError::DoubleSignPrevented)
            );
            assert_eq!(
                restarted
                    .safe_sign_vote_persistent(&mut reopened, 10, 0, VotePhase::Prepare, h1)
                    .err(),
                Some(ValidatorError::RollbackAttempt)
            );
            assert!(restarted
                .safe_sign_vote_persistent(&mut reopened, 10, 1, VotePhase::PreCommit, h1)
                .is_ok());
        }

        let _ = fs::remove_dir_all(&dir);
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

    #[test]
    fn watermark_deserialization_rejects_oversized_blob() {
        let mut store = InMemoryStorage::default();
        let oversized = vec![0u8; MAX_WATERMARK_BYTES as usize + 1];
        store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::ValidatorState,
                key: VALIDATOR_WATERMARK_KEY.to_vec(),
                value: oversized,
            }])
            .unwrap();
        assert!(matches!(
            SigningWatermark::load_from_store(&store),
            Err(ValidatorError::PersistenceError(_))
        ));
    }
}
