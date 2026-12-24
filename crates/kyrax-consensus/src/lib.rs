//! # kyrax-consensus
//!
//! IMPORTANT WARNING:
//! The original KYRAX consensus protocol is currently in Phase 2 RESEARCH.
//! No unproven algorithm in this crate may secure real economic value or Mainnet assets.
//!
//! Audit hardening (Phase A & B):
//! - `SignedConsensusVote` with mandatory Ed25519 signature, derived-address, and `chain_id` checks
//! - Overflow-safe `u128` quorum arithmetic and deduplicated `QuorumModel` validator registry
//! - Strict `Prepare -> PreCommit -> Commit` phase transition enforcement inside a single round
//! - Verifiable, deduplicated `EquivocationEvidence` excluding equivocators from vote tallies
//!
//! Remaining unimplemented layers (tracked in `KYRAX_CONSENSUS_SECURITY_AUDIT.md`):
//! - Multi-round view-change / cross-round lock carrying (`KYRAX-AUD-006`)
//! - Crash-safe persistent storage & WAL recovery (`KYRAX-AUD-003`)
//! - Live P2P transport, rate limiting, and future-round buffering (`KYRAX-AUD-011`)

use kyrax_cryptography::{sha256_domain, DigitalSignature, KeyPair, PublicKey};
use kyrax_types::{Address, BlockHeight, ChainId, Hash256, Round};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use thiserror::Error;

pub mod sim;

/// Explicit phase flag guarding accidental production usage.
pub const CONSENSUS_MATURITY_STATUS: &str = "RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE";

/// Validator entry participating in consensus research simulations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatorInfo {
    pub address: Address,
    pub voting_power: u64,
    pub active: bool,
}

/// Abstract vote phase for evaluating finality safety conditions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum VotePhase {
    Prepare,
    PreCommit,
    Commit,
}

/// Unsigned consensus vote payload bound to a specific chain, height, round, and phase.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsensusVote {
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub round: Round,
    pub phase: VotePhase,
    pub block_hash: Hash256,
    pub voter: Address,
}

impl ConsensusVote {
    /// Deterministic canonical serialization for signature computation.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ConsensusError> {
        bincode::serialize(self).map_err(|e| ConsensusError::Serialization(e.to_string()))
    }

    /// Domain-separated SHA-256 digest preventing cross-context signature replay.
    pub fn signing_digest(&self) -> Result<Hash256, ConsensusError> {
        Ok(sha256_domain(
            b"KYRAX_CONSENSUS_VOTE_V1",
            &self.canonical_bytes()?,
        ))
    }
}

/// Signed consensus vote carrying voter public key and detached Ed25519 signature.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedConsensusVote {
    pub vote: ConsensusVote,
    pub voter_public_key: PublicKey,
    pub signature: DigitalSignature,
}

impl fmt::Debug for SignedConsensusVote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedConsensusVote")
            .field("vote", &self.vote)
            .field("voter_public_key", &self.voter_public_key)
            .field("signature", &"[64-byte Ed25519]")
            .finish()
    }
}

impl SignedConsensusVote {
    /// Signs a vote payload using `keypair`, verifying that `vote.voter` matches `keypair`.
    pub fn sign_with(vote: ConsensusVote, keypair: &KeyPair) -> Result<Self, ConsensusError> {
        let voter_public_key = keypair.public_key();
        if voter_public_key.derive_address() != vote.voter {
            return Err(ConsensusError::VoterAddressMismatch);
        }
        let digest = vote.signing_digest()?;
        let signature = keypair.sign(digest.as_bytes());
        Ok(Self {
            vote,
            voter_public_key,
            signature,
        })
    }

    /// Verifies `chain_id`, derived voter address match, and Ed25519 signature.
    pub fn verify(&self, expected_chain_id: &ChainId) -> Result<(), ConsensusError> {
        if &self.vote.chain_id != expected_chain_id {
            return Err(ConsensusError::ChainIdMismatch);
        }
        if self.voter_public_key.derive_address() != self.vote.voter {
            return Err(ConsensusError::VoterAddressMismatch);
        }
        let digest = self.vote.signing_digest()?;
        self.voter_public_key
            .verify(digest.as_bytes(), &self.signature)
            .map_err(|_| ConsensusError::InvalidSignature)
    }
}

/// Cryptographically verifiable record of a validator double-voting for the same
/// `(chain_id, height, round, phase)` with two distinct block hashes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquivocationEvidence {
    pub first_vote: SignedConsensusVote,
    pub conflicting_vote: SignedConsensusVote,
}

impl EquivocationEvidence {
    /// Verifies both signed votes and confirms they represent provable equivocation.
    pub fn verify(&self, expected_chain_id: &ChainId) -> Result<(), ConsensusError> {
        self.first_vote.verify(expected_chain_id)?;
        self.conflicting_vote.verify(expected_chain_id)?;
        if !QuorumModel::detect_equivocation(&self.first_vote.vote, &self.conflicting_vote.vote) {
            return Err(ConsensusError::InvalidEquivocationEvidence);
        }
        Ok(())
    }
}

/// Trait defining the future KYRAX original consensus engine interface.
pub trait ConsensusEngine: Send + Sync {
    fn select_proposer(&self, height: BlockHeight, round: Round)
        -> Result<Address, ConsensusError>;
    fn quorum_threshold(&self) -> Result<u128, ConsensusError>;
    fn is_finalized(&self, height: BlockHeight, block_hash: Hash256, vote_power: u128) -> bool;
}

/// Reference partial-synchrony quorum calculator using strict > 2/3 voting power rule
/// with deduplicated validators and overflow-safe `u128` arithmetic.
#[derive(Clone, Debug)]
pub struct QuorumModel {
    validators: BTreeMap<Address, ValidatorInfo>,
}

impl QuorumModel {
    /// Validates uniqueness, positive voting power, and `u128` sum bounds before construction.
    pub fn new(validators: Vec<ValidatorInfo>) -> Result<Self, ConsensusError> {
        if validators.is_empty() {
            return Err(ConsensusError::EmptyValidatorSet);
        }

        let mut registry = BTreeMap::new();
        let mut active_total = 0u128;
        for info in validators {
            if info.voting_power == 0 {
                return Err(ConsensusError::InvalidValidatorPower);
            }
            if registry.contains_key(&info.address) {
                return Err(ConsensusError::DuplicateValidator);
            }
            if info.active {
                active_total = active_total
                    .checked_add(u128::from(info.voting_power))
                    .ok_or(ConsensusError::VotingPowerOverflow)?;
            }
            registry.insert(info.address, info);
        }

        if active_total == 0 {
            return Err(ConsensusError::EmptyValidatorSet);
        }

        Ok(Self {
            validators: registry,
        })
    }

    pub fn validators(&self) -> impl Iterator<Item = &ValidatorInfo> {
        self.validators.values()
    }

    pub fn active_count(&self) -> usize {
        self.validators.values().filter(|v| v.active).count()
    }

    pub fn total_active_power(&self) -> Result<u128, ConsensusError> {
        let mut total = 0u128;
        for v in self.validators.values().filter(|v| v.active) {
            total = total
                .checked_add(u128::from(v.voting_power))
                .ok_or(ConsensusError::VotingPowerOverflow)?;
        }
        Ok(total)
    }

    /// Strict supermajority threshold computed in `u128`: floor(2 * total / 3) + 1.
    /// Ensures any two quorums intersect in at least one honest validator when f < n/3.
    pub fn supermajority_threshold(&self) -> Result<u128, ConsensusError> {
        let total = self.total_active_power()?;
        if total == 0 {
            return Err(ConsensusError::EmptyValidatorSet);
        }
        let two_thirds = total
            .checked_mul(2)
            .ok_or(ConsensusError::VotingPowerOverflow)?
            / 3;
        two_thirds
            .checked_add(1)
            .ok_or(ConsensusError::VotingPowerOverflow)
    }

    /// Baseline deterministic proposer selector over active validators.
    /// Future research compares this against VRF-weighted leader election.
    pub fn select_proposer_round_robin(
        &self,
        height: BlockHeight,
        round: Round,
    ) -> Result<Address, ConsensusError> {
        let active: Vec<&ValidatorInfo> = self.validators.values().filter(|v| v.active).collect();
        if active.is_empty() {
            return Err(ConsensusError::EmptyValidatorSet);
        }
        let sum = u128::from(height) + u128::from(round);
        let idx = (sum % (active.len() as u128)) as usize;
        Ok(active[idx].address)
    }

    /// Lookup voting power for an active validator.
    pub fn active_power_of(&self, addr: &Address) -> u64 {
        self.validators
            .get(addr)
            .filter(|v| v.active)
            .map(|v| v.voting_power)
            .unwrap_or(0)
    }

    /// Detects double-signing equivocation for the same `(chain_id, height, round, phase)`
    /// with two distinct block hashes.
    pub fn detect_equivocation(a: &ConsensusVote, b: &ConsensusVote) -> bool {
        a.chain_id == b.chain_id
            && a.voter == b.voter
            && a.height == b.height
            && a.round == b.round
            && a.phase == b.phase
            && a.block_hash != b.block_hash
    }
}

/// Phase 2 state-machine tracking a single height/round with mandatory signature verification,
/// strict `Prepare -> PreCommit -> Commit` transitions, and deduplicated equivocation evidence.
///
/// NOTE: Multi-round view-change and disk persistence are NOT implemented yet.
pub struct ConsensusRoundState {
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub round: Round,
    pub locked_hash: Option<Hash256>,
    pub precommitted_hash: Option<Hash256>,
    pub finalized_hash: Option<Hash256>,
    votes: BTreeMap<(VotePhase, Address), SignedConsensusVote>,
    evidence: BTreeMap<(VotePhase, Address), EquivocationEvidence>,
}

impl ConsensusRoundState {
    pub fn new(chain_id: ChainId, height: BlockHeight, round: Round) -> Self {
        Self {
            chain_id,
            height,
            round,
            locked_hash: None,
            precommitted_hash: None,
            finalized_hash: None,
            votes: BTreeMap::new(),
            evidence: BTreeMap::new(),
        }
    }

    pub fn evidence(&self) -> Vec<&EquivocationEvidence> {
        self.evidence.values().collect()
    }

    pub fn evidence_count(&self) -> usize {
        self.evidence.len()
    }

    /// Verifies and records a signed consensus vote, enforces strict phase ordering
    /// (`Prepare -> PreCommit -> Commit`) and locked-block rules, and stores deduplicated
    /// `EquivocationEvidence` while excluding equivocating voters from tallies.
    pub fn record_vote(
        &mut self,
        model: &QuorumModel,
        signed_vote: SignedConsensusVote,
    ) -> Result<(), ConsensusError> {
        // Mandatory cryptographic verification before trusting any field
        signed_vote.verify(&self.chain_id)?;

        let vote = &signed_vote.vote;
        if vote.height != self.height || vote.round != self.round {
            return Err(ConsensusError::WrongHeightOrRound);
        }
        if model.active_power_of(&vote.voter) == 0 {
            return Err(ConsensusError::UnknownValidator);
        }

        // Reject conflicting votes and emit deduplicated verifiable EquivocationEvidence
        let key = (vote.phase, vote.voter);
        if let Some(existing) = self.votes.get(&key) {
            if QuorumModel::detect_equivocation(&existing.vote, vote) {
                self.evidence
                    .entry(key)
                    .or_insert_with(|| EquivocationEvidence {
                        first_vote: existing.clone(),
                        conflicting_vote: signed_vote,
                    });
                return Err(ConsensusError::EquivocationDetected);
            }
            return Ok(()); // Idempotent duplicate
        }

        // Strict phase ordering & lock enforcement
        match vote.phase {
            VotePhase::Prepare => {
                if self
                    .locked_hash
                    .is_some_and(|locked| vote.block_hash != locked)
                {
                    return Err(ConsensusError::LockedBlockViolation);
                }
            }
            VotePhase::PreCommit => {
                let locked = self.locked_hash.ok_or(ConsensusError::PrematureVotePhase)?;
                if vote.block_hash != locked {
                    return Err(ConsensusError::LockedBlockViolation);
                }
            }
            VotePhase::Commit => {
                let locked = self.locked_hash.ok_or(ConsensusError::PrematureVotePhase)?;
                let precommitted = self
                    .precommitted_hash
                    .ok_or(ConsensusError::PrematureVotePhase)?;
                if vote.block_hash != locked || vote.block_hash != precommitted {
                    return Err(ConsensusError::LockedBlockViolation);
                }
            }
        }

        let target_hash = vote.block_hash;
        let phase = vote.phase;
        self.votes.insert(key, signed_vote);

        let threshold = model.supermajority_threshold()?;
        let tallied = self.vote_power_for(model, phase, target_hash)?;
        if tallied >= threshold {
            match phase {
                VotePhase::Prepare => {
                    if self.locked_hash.is_none() {
                        self.locked_hash = Some(target_hash);
                    }
                }
                VotePhase::PreCommit => {
                    if self.locked_hash != Some(target_hash) {
                        return Err(ConsensusError::SafetyInvariantViolation);
                    }
                    if self.precommitted_hash.is_none() {
                        self.precommitted_hash = Some(target_hash);
                    }
                }
                VotePhase::Commit => {
                    if self.locked_hash != Some(target_hash)
                        || self.precommitted_hash != Some(target_hash)
                        || self.finalized_hash.is_some_and(|prev| prev != target_hash)
                    {
                        return Err(ConsensusError::SafetyInvariantViolation);
                    }
                    self.finalized_hash = Some(target_hash);
                }
            }
        }

        Ok(())
    }

    /// Computes non-equivocating voting power supporting `hash` in `phase` using checked `u128`.
    pub fn vote_power_for(
        &self,
        model: &QuorumModel,
        phase: VotePhase,
        hash: Hash256,
    ) -> Result<u128, ConsensusError> {
        let mut total = 0u128;
        for ((p, addr), signed_vote) in &self.votes {
            if *p == phase
                && signed_vote.vote.block_hash == hash
                && !self.evidence.contains_key(&(*p, *addr))
            {
                total = total
                    .checked_add(u128::from(model.active_power_of(addr)))
                    .ok_or(ConsensusError::VotingPowerOverflow)?;
            }
        }
        Ok(total)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConsensusError {
    #[error("validator set has zero active voting power")]
    EmptyValidatorSet,
    #[error("validator voting power must be greater than zero")]
    InvalidValidatorPower,
    #[error("duplicate validator address in quorum set")]
    DuplicateValidator,
    #[error("voting power calculation overflow")]
    VotingPowerOverflow,
    #[error("vote serialization failed: {0}")]
    Serialization(String),
    #[error("vote chain id does not match expected network chain id")]
    ChainIdMismatch,
    #[error("voter address does not match public key derivation")]
    VoterAddressMismatch,
    #[error("consensus vote signature verification failed")]
    InvalidSignature,
    #[error("invalid or non-equivocating evidence payload")]
    InvalidEquivocationEvidence,
    #[error("vote height or round does not match current state machine")]
    WrongHeightOrRound,
    #[error("voter is not an active validator in the quorum set")]
    UnknownValidator,
    #[error("equivocation detected for validator")]
    EquivocationDetected,
    #[error("vote arrived before prerequisite quorum phase completed")]
    PrematureVotePhase,
    #[error("vote conflicts with locked block hash")]
    LockedBlockViolation,
    #[error("critical safety invariant violated: conflicting finalized hashes")]
    SafetyInvariantViolation,
    #[error("consensus algorithm is still in unproven research phase")]
    NotProductionReady,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_chain_id() -> ChainId {
        ChainId::new("kyrax-local-devnet-0").unwrap()
    }

    fn sample_validators_and_keys(count: usize) -> (QuorumModel, Vec<KeyPair>) {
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

    fn signed_vote(
        chain_id: &ChainId,
        height: BlockHeight,
        round: Round,
        phase: VotePhase,
        block_hash: Hash256,
        kp: &KeyPair,
    ) -> SignedConsensusVote {
        SignedConsensusVote::sign_with(
            ConsensusVote {
                chain_id: chain_id.clone(),
                height,
                round,
                phase,
                block_hash,
                voter: kp.public_key().derive_address(),
            },
            kp,
        )
        .unwrap()
    }

    #[test]
    fn supermajority_threshold_matches_bft_bound() {
        let (model, _) = sample_validators_and_keys(4);
        assert_eq!(model.supermajority_threshold().unwrap(), 3);
    }

    #[test]
    fn supermajority_threshold_handles_large_u64_power_without_overflow() {
        let k1 = KeyPair::generate();
        let k2 = KeyPair::generate();
        let k3 = KeyPair::generate();
        let model = QuorumModel::new(vec![
            ValidatorInfo {
                address: k1.public_key().derive_address(),
                voting_power: u64::MAX / 2,
                active: true,
            },
            ValidatorInfo {
                address: k2.public_key().derive_address(),
                voting_power: u64::MAX / 2,
                active: true,
            },
            ValidatorInfo {
                address: k3.public_key().derive_address(),
                voting_power: 100,
                active: true,
            },
        ])
        .unwrap();

        let total = u128::from(u64::MAX / 2) * 2 + 100;
        let expected = (total * 2) / 3 + 1;
        assert_eq!(model.total_active_power().unwrap(), total);
        assert_eq!(model.supermajority_threshold().unwrap(), expected);
    }

    #[test]
    fn quorum_model_rejects_duplicate_and_zero_power_validators() {
        let kp = KeyPair::generate();
        let addr = kp.public_key().derive_address();
        let dup_err = QuorumModel::new(vec![
            ValidatorInfo {
                address: addr,
                voting_power: 10,
                active: true,
            },
            ValidatorInfo {
                address: addr,
                voting_power: 10,
                active: true,
            },
        ])
        .unwrap_err();
        assert_eq!(dup_err, ConsensusError::DuplicateValidator);

        let zero_err = QuorumModel::new(vec![ValidatorInfo {
            address: addr,
            voting_power: 0,
            active: true,
        }])
        .unwrap_err();
        assert_eq!(zero_err, ConsensusError::InvalidValidatorPower);
    }

    #[test]
    fn rejects_forged_signature_wrong_chain_id_and_voter_mismatch() {
        let chain_id = test_chain_id();
        let other_chain = ChainId::new("kyrax-other-net").unwrap();
        let (model, keys) = sample_validators_and_keys(4);
        let mut round = ConsensusRoundState::new(chain_id.clone(), 1, 0);
        let h = Hash256::from_bytes([0x11; 32]);

        // Tampered block hash invalidates signature
        let mut forged = signed_vote(&chain_id, 1, 0, VotePhase::Prepare, h, &keys[0]);
        forged.vote.block_hash = Hash256::from_bytes([0x22; 32]);
        assert_eq!(
            round.record_vote(&model, forged).unwrap_err(),
            ConsensusError::InvalidSignature
        );

        // Wrong chain_id rejected
        let wrong_chain = signed_vote(&other_chain, 1, 0, VotePhase::Prepare, h, &keys[0]);
        assert_eq!(
            round.record_vote(&model, wrong_chain).unwrap_err(),
            ConsensusError::ChainIdMismatch
        );

        // Signature from keys[1] claiming voter address of keys[0] rejected
        let mut spoofed = signed_vote(&chain_id, 1, 0, VotePhase::Prepare, h, &keys[1]);
        spoofed.vote.voter = keys[0].public_key().derive_address();
        assert_eq!(
            round.record_vote(&model, spoofed).unwrap_err(),
            ConsensusError::VoterAddressMismatch
        );
    }

    #[test]
    fn detects_verifiable_equivocation_deduplicates_and_excludes_from_tally() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let mut round = ConsensusRoundState::new(chain_id.clone(), 10, 0);
        let h1 = Hash256::from_bytes([1u8; 32]);
        let h2 = Hash256::from_bytes([2u8; 32]);

        let v1 = signed_vote(&chain_id, 10, 0, VotePhase::Prepare, h1, &keys[0]);
        let v2 = signed_vote(&chain_id, 10, 0, VotePhase::Prepare, h2, &keys[0]);
        round.record_vote(&model, v1).unwrap();

        assert_eq!(
            round.record_vote(&model, v2.clone()).unwrap_err(),
            ConsensusError::EquivocationDetected
        );
        // Repeating the conflicting vote must NOT grow evidence unboundedly
        assert_eq!(
            round.record_vote(&model, v2).unwrap_err(),
            ConsensusError::EquivocationDetected
        );
        assert_eq!(round.evidence_count(), 1);
        assert!(round.evidence()[0].verify(&chain_id).is_ok());

        // Equivocating validator's earlier h1 vote is excluded from tally
        assert_eq!(
            round
                .vote_power_for(&model, VotePhase::Prepare, h1)
                .unwrap(),
            0
        );
    }

    #[test]
    fn rejects_premature_precommit_and_commit_without_prior_quorums() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let mut round = ConsensusRoundState::new(chain_id.clone(), 55, 0);
        let block_a = Hash256::from_bytes([0xaa; 32]);

        // PreCommit before Prepare quorum MUST fail
        assert_eq!(
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 55, 0, VotePhase::PreCommit, block_a, &keys[0]),
                )
                .unwrap_err(),
            ConsensusError::PrematureVotePhase
        );

        // Commit before Prepare/PreCommit quorum MUST fail
        assert_eq!(
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 55, 0, VotePhase::Commit, block_a, &keys[0]),
                )
                .unwrap_err(),
            ConsensusError::PrematureVotePhase
        );

        // After Prepare quorum, Commit WITHOUT PreCommit quorum MUST STILL fail
        for kp in &keys[0..3] {
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 55, 0, VotePhase::Prepare, block_a, kp),
                )
                .unwrap();
        }
        assert_eq!(round.locked_hash, Some(block_a));
        assert_eq!(
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 55, 0, VotePhase::Commit, block_a, &keys[0]),
                )
                .unwrap_err(),
            ConsensusError::PrematureVotePhase
        );
        assert_eq!(round.finalized_hash, None);
    }

    #[test]
    fn enforces_prepare_precommit_commit_sequence_and_locks_block() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let mut round = ConsensusRoundState::new(chain_id.clone(), 42, 0);
        let block_a = Hash256::from_bytes([0xaa; 32]);
        let block_b = Hash256::from_bytes([0xbb; 32]);

        // Phase 1: Prepare quorum locks block_a
        for kp in &keys[0..3] {
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 42, 0, VotePhase::Prepare, block_a, kp),
                )
                .unwrap();
        }
        assert_eq!(round.locked_hash, Some(block_a));

        // Conflicting Prepare and PreCommit MUST be rejected once locked on block_a
        assert_eq!(
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 42, 0, VotePhase::Prepare, block_b, &keys[3]),
                )
                .unwrap_err(),
            ConsensusError::LockedBlockViolation
        );
        assert_eq!(
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 42, 0, VotePhase::PreCommit, block_b, &keys[3]),
                )
                .unwrap_err(),
            ConsensusError::LockedBlockViolation
        );

        // Phase 2: PreCommit quorum enables Commit phase
        for kp in &keys[0..3] {
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 42, 0, VotePhase::PreCommit, block_a, kp),
                )
                .unwrap();
        }
        assert_eq!(round.precommitted_hash, Some(block_a));

        // Phase 3: Commit quorum finalizes block_a
        for kp in &keys[0..3] {
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 42, 0, VotePhase::Commit, block_a, kp),
                )
                .unwrap();
        }
        assert_eq!(round.finalized_hash, Some(block_a));
    }

    #[test]
    fn round_robin_proposer_cycles_deterministically() {
        let (model, _) = sample_validators_and_keys(4);
        assert_eq!(
            model.select_proposer_round_robin(0, 0).unwrap(),
            model.select_proposer_round_robin(4, 0).unwrap()
        );
    }
}
