//! # kyrax-consensus
//!
//! IMPORTANT WARNING:
//! The original KYRAX consensus protocol is currently in Phase 2 RESEARCH.
//! No unproven algorithm in this crate may secure real economic value or Mainnet assets.
//!
//! Audit hardening (Phase A, B & C):
//! - `SignedConsensusVote` with mandatory Ed25519 signature, derived-address, and `chain_id` checks
//! - Overflow-safe `u128` quorum arithmetic and deduplicated `QuorumModel` validator registry
//! - Strict `Prepare -> PreCommit -> Commit` phase transition enforcement inside a single round
//! - Verifiable, deduplicated `EquivocationEvidence` excluding equivocators from vote tallies
//! - `QuorumCertificate` verification and `HeightConsensusState` cross-round lock carrying
//!
//! Remaining unimplemented layers (tracked in `KYRAX_CONSENSUS_SECURITY_AUDIT.md`):
//! - Live P2P transport, rate limiting, and future-round buffering (`KYRAX-AUD-011`)
//! - Constant-size signature deserializer hardening (`KYRAX-AUD-012`)

use bincode::Options;
use kyrax_cryptography::{sha256_domain, DigitalSignature, KeyPair, PublicKey};
use kyrax_types::{Address, BlockHeight, ChainId, Hash256, Round};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use thiserror::Error;

pub mod compact_qc;
pub mod sim;
pub mod view_change;

#[cfg(feature = "bls-qc")]
pub use compact_qc::RegistryBlsVerifier;
pub use compact_qc::{
    AggregatedBlsSignature, AggregatedQuorumCertificate, BlsVerifier, CompactNewViewMessage,
    CompactViewChangeRef, SignerBitmap, BLS_SIG_MIN_SIG_LEN, DST_BLS_VIEW_CHANGE_V1,
    DST_BLS_VOTE_V1,
};
pub use view_change::{
    select_highest_qc, BlockProposal, NewViewMessage, RoundTimeoutDriver, SignedNewView,
    SignedProposal, SignedViewChange, ViewChangeMessage,
};

/// Explicit phase flag guarding accidental production usage.
pub const CONSENSUS_MATURITY_STATUS: &str = "RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE";
const MAX_HEIGHT_STATE_BYTES: u64 = 16 * 1024 * 1024;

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
#[derive(Clone, Debug, Serialize, Deserialize)]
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

    /// Assembles a verifiable `QuorumCertificate` from non-equivocating signed votes for
    /// `(phase, hash)` once strict supermajority voting power is reached.
    pub fn build_quorum_certificate(
        &self,
        model: &QuorumModel,
        phase: VotePhase,
        hash: Hash256,
    ) -> Result<QuorumCertificate, ConsensusError> {
        let votes: Vec<SignedConsensusVote> = self
            .votes
            .iter()
            .filter(|((p, addr), sv)| {
                *p == phase
                    && sv.vote.block_hash == hash
                    && !self.evidence.contains_key(&(*p, *addr))
            })
            .map(|(_, sv)| sv.clone())
            .collect();

        let qc = QuorumCertificate {
            chain_id: self.chain_id.clone(),
            height: self.height,
            round: self.round,
            phase,
            block_hash: hash,
            votes,
        };
        let equivocators: BTreeSet<Address> = self
            .evidence
            .keys()
            .filter(|(p, _)| *p == phase)
            .map(|(_, addr)| *addr)
            .collect();
        qc.verify_excluding(&self.chain_id, model, &equivocators)?;
        Ok(qc)
    }
}

/// Cryptographically verifiable proof that a strict > 2/3 supermajority voted for the same
/// `(chain_id, height, round, phase, block_hash)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuorumCertificate {
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub round: Round,
    pub phase: VotePhase,
    pub block_hash: Hash256,
    pub votes: Vec<SignedConsensusVote>,
}

impl QuorumCertificate {
    /// Verifies chain binding, uniqueness of voters, Ed25519 signatures, field consistency,
    /// and strict > 2/3 voting power computed in checked `u128`.
    pub fn verify(
        &self,
        expected_chain_id: &ChainId,
        model: &QuorumModel,
    ) -> Result<(), ConsensusError> {
        self.verify_excluding(expected_chain_id, model, &BTreeSet::new())
    }

    /// Same verification as `verify`, while additionally rejecting any vote from a validator
    /// in `excluded` (e.g. validators with recorded `EquivocationEvidence`).
    pub fn verify_excluding(
        &self,
        expected_chain_id: &ChainId,
        model: &QuorumModel,
        excluded: &BTreeSet<Address>,
    ) -> Result<(), ConsensusError> {
        if &self.chain_id != expected_chain_id {
            return Err(ConsensusError::ChainIdMismatch);
        }
        let mut seen = BTreeSet::new();
        let mut power = 0u128;
        for sv in &self.votes {
            sv.verify(expected_chain_id)?;
            let v = &sv.vote;
            if v.height != self.height
                || v.round != self.round
                || v.phase != self.phase
                || v.block_hash != self.block_hash
            {
                return Err(ConsensusError::InvalidQuorumCertificate);
            }
            if excluded.contains(&v.voter) {
                return Err(ConsensusError::EquivocationDetected);
            }
            if !seen.insert(v.voter) {
                return Err(ConsensusError::DuplicateVoteInCertificate);
            }
            let vp = model.active_power_of(&v.voter);
            if vp == 0 {
                return Err(ConsensusError::UnknownValidator);
            }
            power = power
                .checked_add(u128::from(vp))
                .ok_or(ConsensusError::VotingPowerOverflow)?;
        }
        let threshold = model.supermajority_threshold()?;
        if power < threshold {
            return Err(ConsensusError::InsufficientQuorumPower);
        }
        Ok(())
    }
}

/// Multi-round state machine for a single height that preserves `locked_hash`, `locked_round`,
/// and `locked_qc` across view changes (`round -> round + k`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HeightConsensusState {
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub current_round: Round,
    pub locked_hash: Option<Hash256>,
    pub locked_round: Option<Round>,
    pub locked_qc: Option<QuorumCertificate>,
    pub finalized_hash: Option<Hash256>,
    pub round_state: ConsensusRoundState,
}

impl HeightConsensusState {
    pub fn new(chain_id: ChainId, height: BlockHeight) -> Self {
        Self {
            round_state: ConsensusRoundState::new(chain_id.clone(), height, 0),
            chain_id,
            height,
            current_round: 0,
            locked_hash: None,
            locked_round: None,
            locked_qc: None,
            finalized_hash: None,
        }
    }

    /// Validates a persisted snapshot against a quorum model and state-machine invariants.
    /// Structurally decodable bincode is not sufficient evidence of a safe snapshot.
    pub fn validate_persisted(&self, model: &QuorumModel) -> Result<(), ConsensusError> {
        if self.round_state.chain_id != self.chain_id
            || self.round_state.height != self.height
            || self.round_state.round != self.current_round
            || self.height == 0
        {
            return Err(ConsensusError::SafetyInvariantViolation);
        }
        if self.finalized_hash.is_some() {
            return Err(ConsensusError::AlreadyFinalized);
        }

        match (self.locked_hash, self.locked_round, self.locked_qc.as_ref()) {
            (None, None, None) => {}
            (Some(hash), Some(round), Some(qc)) => {
                if round > self.current_round
                    || qc.height != self.height
                    || qc.round != round
                    || qc.phase != VotePhase::Prepare
                    || qc.block_hash != hash
                {
                    return Err(ConsensusError::InvalidQuorumCertificate);
                }
                qc.verify(&self.chain_id, model)?;
            }
            _ => return Err(ConsensusError::SafetyInvariantViolation),
        }

        if self.round_state.locked_hash.is_some()
            && self.locked_hash != self.round_state.locked_hash
        {
            return Err(ConsensusError::LockedBlockViolation);
        }
        if self.locked_round == Some(self.current_round)
            && self.round_state.locked_hash != self.locked_hash
        {
            return Err(ConsensusError::LockedBlockViolation);
        }
        if let Some(precommitted) = self.round_state.precommitted_hash {
            if self.locked_hash != Some(precommitted) {
                return Err(ConsensusError::LockedBlockViolation);
            }
        }
        if let Some(finalized) = self.round_state.finalized_hash {
            if self.round_state.precommitted_hash != Some(finalized)
                || self.locked_hash != Some(finalized)
            {
                return Err(ConsensusError::SafetyInvariantViolation);
            }
        }
        Ok(())
    }

    /// Records a signed vote while preserving cross-round lock safety.
    pub fn record_vote(
        &mut self,
        model: &QuorumModel,
        signed_vote: SignedConsensusVote,
    ) -> Result<(), ConsensusError> {
        signed_vote.verify(&self.chain_id)?;
        let vote = &signed_vote.vote;
        if vote.height != self.height || vote.round != self.current_round {
            return Err(ConsensusError::WrongHeightOrRound);
        }
        // Cross-round lock safety: reject votes conflicting with an active lock from any round
        if self
            .locked_hash
            .is_some_and(|locked| vote.block_hash != locked)
        {
            // Capture verifiable equivocation evidence if this voter already voted differently
            // for the same (height, round, phase) before rejecting on the active lock.
            let key = (vote.phase, vote.voter);
            if model.active_power_of(&vote.voter) > 0 {
                if let Some(existing) = self.round_state.votes.get(&key) {
                    if QuorumModel::detect_equivocation(&existing.vote, vote) {
                        let entry = self.round_state.evidence.entry(key);
                        entry.or_insert_with(|| EquivocationEvidence {
                            first_vote: existing.clone(),
                            conflicting_vote: signed_vote,
                        });
                        return Err(ConsensusError::EquivocationDetected);
                    }
                }
            }
            return Err(ConsensusError::LockedBlockViolation);
        }

        self.round_state.record_vote(model, signed_vote)?;

        if let Some(round_locked) = self.round_state.locked_hash {
            if self.locked_round != Some(self.current_round)
                || self.locked_hash != Some(round_locked)
            {
                let qc = self.round_state.build_quorum_certificate(
                    model,
                    VotePhase::Prepare,
                    round_locked,
                )?;
                self.locked_hash = Some(round_locked);
                self.locked_round = Some(self.current_round);
                self.locked_qc = Some(qc);
            }
        }

        if let Some(round_finalized) = self.round_state.finalized_hash {
            if self
                .finalized_hash
                .is_some_and(|prev| prev != round_finalized)
            {
                return Err(ConsensusError::SafetyInvariantViolation);
            }
            self.finalized_hash = Some(round_finalized);
        }
        Ok(())
    }

    /// Advances monotonically to `new_round`, verifying any justifying `Prepare` QC and
    /// enforcing explicit cross-round lock rules:
    /// - `qc.round < locked_round`: rejected with `StaleQuorumCertificate` (never downgrades lock).
    /// - `qc.round == locked_round && qc.block_hash != locked_hash`: rejected with
    ///   `SafetyInvariantViolation` (conflicting quorum at same round).
    /// - `qc.round > locked_round`: replaces the lock ONLY when `qc` is a cryptographically
    ///   verified `Prepare` QC for `self.height` with `qc.round < new_round` and strict `> 2/3`
    ///   voting power (safe under the `< 1/3` Byzantine fault assumption).
    /// - `justification_qc == None`: preserves the existing lock unchanged.
    pub fn advance_round(
        &mut self,
        new_round: Round,
        justification_qc: Option<QuorumCertificate>,
        model: &QuorumModel,
    ) -> Result<(), ConsensusError> {
        if self.finalized_hash.is_some() {
            return Err(ConsensusError::AlreadyFinalized);
        }
        if new_round <= self.current_round {
            return Err(ConsensusError::InvalidRoundTransition);
        }

        if let Some(qc) = justification_qc {
            qc.verify(&self.chain_id, model)?;
            if qc.height != self.height || qc.phase != VotePhase::Prepare || qc.round >= new_round {
                return Err(ConsensusError::InvalidQuorumCertificate);
            }
            match self.locked_round {
                Some(r) if qc.round < r => {
                    return Err(ConsensusError::StaleQuorumCertificate);
                }
                Some(r) if qc.round == r && self.locked_hash != Some(qc.block_hash) => {
                    return Err(ConsensusError::SafetyInvariantViolation);
                }
                _ => {
                    self.locked_hash = Some(qc.block_hash);
                    self.locked_round = Some(qc.round);
                    self.locked_qc = Some(qc);
                }
            }
        }

        self.current_round = new_round;
        self.round_state = ConsensusRoundState::new(self.chain_id.clone(), self.height, new_round);
        Ok(())
    }

    /// Canonical snapshot encoding for durable crash-recovery storage.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ConsensusError> {
        bincode::serialize(self).map_err(|e| ConsensusError::Serialization(e.to_string()))
    }

    /// Decodes a persisted height-state snapshot (fail-closed on corruption or oversized data).
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ConsensusError> {
        if bytes.len() as u64 > MAX_HEIGHT_STATE_BYTES {
            return Err(ConsensusError::Serialization(
                "height state snapshot exceeds maximum allowed size".into(),
            ));
        }
        bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .with_limit(MAX_HEIGHT_STATE_BYTES)
            .deserialize(bytes)
            .map_err(|e| ConsensusError::Serialization(e.to_string()))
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
    #[error("quorum certificate failed structural or binding checks")]
    InvalidQuorumCertificate,
    #[error("duplicate voter detected inside quorum certificate")]
    DuplicateVoteInCertificate,
    #[error("quorum certificate lacks strict >2/3 voting power")]
    InsufficientQuorumPower,
    #[error("quorum certificate round is older than active locked round")]
    StaleQuorumCertificate,
    #[error("cannot advance to a round less than or equal to the current round")]
    InvalidRoundTransition,
    #[error("height is already finalized and cannot advance rounds")]
    AlreadyFinalized,
    #[error("NewView signer does not match deterministic proposer for target round")]
    InvalidNewViewProposer,
    #[error("NewView selected_qc does not match highest verified QC in ViewChange quorum")]
    InvalidNewViewSelection,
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

    #[test]
    fn multi_round_view_change_preserves_locked_block_and_blocks_fork() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let mut hstate = HeightConsensusState::new(chain_id.clone(), 77);
        let block_a = Hash256::from_bytes([0xaa; 32]);
        let block_b = Hash256::from_bytes([0xbb; 32]);

        // Round 0 achieves Prepare quorum for block_a and captures locked_qc
        for kp in &keys[0..3] {
            hstate
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 77, 0, VotePhase::Prepare, block_a, kp),
                )
                .unwrap();
        }
        assert_eq!(hstate.locked_hash, Some(block_a));
        assert_eq!(hstate.locked_round, Some(0));
        let lock_qc = hstate.locked_qc.clone().expect("Prepare QC captured");

        // Advance to round 1 carrying lock_qc
        hstate.advance_round(1, Some(lock_qc), &model).unwrap();
        assert_eq!(hstate.current_round, 1);
        assert_eq!(hstate.locked_hash, Some(block_a));

        // Conflicting vote for block_b in round 1 MUST be rejected by cross-round lock
        assert_eq!(
            hstate
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 77, 1, VotePhase::Prepare, block_b, &keys[0]),
                )
                .unwrap_err(),
            ConsensusError::LockedBlockViolation
        );

        // Completing Prepare -> PreCommit -> Commit for block_a in round 1 finalizes safely
        for phase in [VotePhase::Prepare, VotePhase::PreCommit, VotePhase::Commit] {
            for kp in &keys[0..3] {
                hstate
                    .record_vote(&model, signed_vote(&chain_id, 77, 1, phase, block_a, kp))
                    .unwrap();
            }
        }
        assert_eq!(hstate.finalized_hash, Some(block_a));
        assert_eq!(
            hstate.advance_round(2, None, &model).unwrap_err(),
            ConsensusError::AlreadyFinalized
        );
    }

    #[test]
    fn advance_round_rejects_backwards_round_and_duplicate_or_insufficient_qc() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let mut hstate = HeightConsensusState::new(chain_id.clone(), 88);
        let block_a = Hash256::from_bytes([0xaa; 32]);

        assert_eq!(
            hstate.advance_round(0, None, &model).unwrap_err(),
            ConsensusError::InvalidRoundTransition
        );

        let v0 = signed_vote(&chain_id, 88, 0, VotePhase::Prepare, block_a, &keys[0]);
        let v1 = signed_vote(&chain_id, 88, 0, VotePhase::Prepare, block_a, &keys[1]);
        let insufficient_qc = QuorumCertificate {
            chain_id: chain_id.clone(),
            height: 88,
            round: 0,
            phase: VotePhase::Prepare,
            block_hash: block_a,
            votes: vec![v0.clone(), v1],
        };
        assert_eq!(
            hstate
                .advance_round(1, Some(insufficient_qc), &model)
                .unwrap_err(),
            ConsensusError::InsufficientQuorumPower
        );

        let dup_qc = QuorumCertificate {
            chain_id,
            height: 88,
            round: 0,
            phase: VotePhase::Prepare,
            block_hash: block_a,
            votes: vec![v0.clone(), v0.clone(), v0],
        };
        assert_eq!(
            hstate.advance_round(1, Some(dup_qc), &model).unwrap_err(),
            ConsensusError::DuplicateVoteInCertificate
        );
    }

    #[test]
    fn height_state_snapshot_roundtrip_preserves_lock() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let mut hstate = HeightConsensusState::new(chain_id.clone(), 91);
        let block_a = Hash256::from_bytes([0x55; 32]);
        for kp in &keys[0..3] {
            hstate
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 91, 0, VotePhase::Prepare, block_a, kp),
                )
                .unwrap();
        }
        let encoded = hstate.to_bytes().unwrap();
        let restored = HeightConsensusState::from_bytes(&encoded).unwrap();
        assert_eq!(restored.locked_hash, Some(block_a));
        assert_eq!(restored.locked_round, Some(0));
        assert!(restored.locked_qc.is_some());
        assert!(restored.validate_persisted(&model).is_ok());

        let mut conflicting_lock = restored.clone();
        conflicting_lock.locked_hash = Some(Hash256::from_bytes([0x66; 32]));
        assert!(conflicting_lock.validate_persisted(&model).is_err());

        let mut orphaned_lock = restored.clone();
        orphaned_lock.locked_qc = None;
        assert!(orphaned_lock.validate_persisted(&model).is_err());
    }

    #[test]
    fn weighted_asymmetric_byzantine_boundary_respects_two_thirds_quorum() {
        let chain_id = test_chain_id();
        let keys: Vec<KeyPair> = (0..4).map(|_| KeyPair::generate()).collect();
        let weights = [40u64, 30, 20, 10]; // total = 100, threshold = 67
        let model = QuorumModel::new(
            keys.iter()
                .zip(weights)
                .map(|(kp, voting_power)| ValidatorInfo {
                    address: kp.public_key().derive_address(),
                    voting_power,
                    active: true,
                })
                .collect(),
        )
        .unwrap();
        assert_eq!(model.supermajority_threshold().unwrap(), 67);

        let block_a = Hash256::from_bytes([0xa1; 32]);
        let mut round = ConsensusRoundState::new(chain_id.clone(), 200, 0);

        // 40 + 20 = 60 (< 67) MUST NOT lock
        round
            .record_vote(
                &model,
                signed_vote(&chain_id, 200, 0, VotePhase::Prepare, block_a, &keys[0]),
            )
            .unwrap();
        round
            .record_vote(
                &model,
                signed_vote(&chain_id, 200, 0, VotePhase::Prepare, block_a, &keys[2]),
            )
            .unwrap();
        assert_eq!(round.locked_hash, None);

        // Adding 10 weight (40 + 20 + 10 = 70 >= 67) locks block_a
        round
            .record_vote(
                &model,
                signed_vote(&chain_id, 200, 0, VotePhase::Prepare, block_a, &keys[3]),
            )
            .unwrap();
        assert_eq!(round.locked_hash, Some(block_a));
    }

    #[test]
    fn rejects_cross_phase_hash_switching_before_lock() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let mut round = ConsensusRoundState::new(chain_id.clone(), 201, 0);
        let a = Hash256::from_bytes([0x0a; 32]);
        let b = Hash256::from_bytes([0x0b; 32]);
        let c = Hash256::from_bytes([0x0c; 32]);

        round
            .record_vote(
                &model,
                signed_vote(&chain_id, 201, 0, VotePhase::Prepare, a, &keys[0]),
            )
            .unwrap();
        assert_eq!(
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 201, 0, VotePhase::PreCommit, b, &keys[0]),
                )
                .unwrap_err(),
            ConsensusError::PrematureVotePhase
        );
        assert_eq!(
            round
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 201, 0, VotePhase::Commit, c, &keys[0]),
                )
                .unwrap_err(),
            ConsensusError::PrematureVotePhase
        );
    }

    #[test]
    fn multi_round_partition_heal_prevents_stale_round_fork_and_finalizes() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let mut hstate = HeightConsensusState::new(chain_id.clone(), 300);
        let block_a = Hash256::from_bytes([0x33; 32]);
        let block_b = Hash256::from_bytes([0x44; 32]);

        // Round 0 locks block_a
        for kp in &keys[0..3] {
            hstate
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 300, 0, VotePhase::Prepare, block_a, kp),
                )
                .unwrap();
        }
        let qc0 = hstate.locked_qc.clone().unwrap();

        // Partitioned round 1 times out without quorum; stale/conflicting vote rejected
        hstate.advance_round(1, Some(qc0.clone()), &model).unwrap();
        assert_eq!(
            hstate
                .record_vote(
                    &model,
                    signed_vote(&chain_id, 300, 1, VotePhase::Prepare, block_b, &keys[3]),
                )
                .unwrap_err(),
            ConsensusError::LockedBlockViolation
        );

        // Partition heals in round 2 carrying original lock; finalizes block_a
        hstate.advance_round(2, Some(qc0), &model).unwrap();
        assert_eq!(hstate.locked_hash, Some(block_a));
        for phase in [VotePhase::Prepare, VotePhase::PreCommit, VotePhase::Commit] {
            for kp in &keys[0..3] {
                hstate
                    .record_vote(&model, signed_vote(&chain_id, 300, 2, phase, block_a, kp))
                    .unwrap();
            }
        }
        assert_eq!(hstate.finalized_hash, Some(block_a));
    }

    #[test]
    fn advance_round_enforces_stale_forged_conflicting_and_higher_qc_rules() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let block_a = Hash256::from_bytes([0xaa; 32]);
        let block_b = Hash256::from_bytes([0xbb; 32]);

        let make_qc = |round: Round, hash: Hash256| QuorumCertificate {
            chain_id: chain_id.clone(),
            height: 400,
            round,
            phase: VotePhase::Prepare,
            block_hash: hash,
            votes: keys[0..3]
                .iter()
                .map(|kp| signed_vote(&chain_id, 400, round, VotePhase::Prepare, hash, kp))
                .collect(),
        };

        let mut hstate = HeightConsensusState::new(chain_id.clone(), 400);
        // Lock on round 2 for block_a
        let qc_r2_a = make_qc(2, block_a);
        hstate.advance_round(3, Some(qc_r2_a), &model).unwrap();
        assert_eq!(hstate.locked_hash, Some(block_a));
        assert_eq!(hstate.locked_round, Some(2));

        // 1. Stale QC (round 1 < locked_round 2) MUST be rejected
        let stale_qc = make_qc(1, block_b);
        assert_eq!(
            hstate.advance_round(4, Some(stale_qc), &model).unwrap_err(),
            ConsensusError::StaleQuorumCertificate
        );
        assert_eq!(hstate.locked_hash, Some(block_a));

        // 2. Conflicting QC at SAME locked round (round 2, block_b != block_a) MUST fail
        let conflict_same_round = make_qc(2, block_b);
        assert_eq!(
            hstate
                .advance_round(4, Some(conflict_same_round), &model)
                .unwrap_err(),
            ConsensusError::SafetyInvariantViolation
        );

        // 3. Forged QC signature MUST fail without advancing round
        let mut forged = make_qc(3, block_b);
        forged.votes[0].vote.block_hash = block_a;
        assert_eq!(
            hstate.advance_round(4, Some(forged), &model).unwrap_err(),
            ConsensusError::InvalidSignature
        );
        assert_eq!(hstate.current_round, 3);

        // 4. QC from future round (>= new_round) MUST fail
        let future_qc = make_qc(4, block_b);
        assert_eq!(
            hstate
                .advance_round(4, Some(future_qc), &model)
                .unwrap_err(),
            ConsensusError::InvalidQuorumCertificate
        );

        // 5. Wrong phase QC (PreCommit instead of Prepare) MUST fail
        let wrong_phase_qc = QuorumCertificate {
            chain_id: chain_id.clone(),
            height: 400,
            round: 3,
            phase: VotePhase::PreCommit,
            block_hash: block_a,
            votes: keys[0..3]
                .iter()
                .map(|kp| signed_vote(&chain_id, 400, 3, VotePhase::PreCommit, block_a, kp))
                .collect(),
        };
        assert_eq!(
            hstate
                .advance_round(4, Some(wrong_phase_qc), &model)
                .unwrap_err(),
            ConsensusError::InvalidQuorumCertificate
        );

        // 6. Strictly higher-round valid Prepare QC (round 3 > locked_round 2) may replace lock
        let higher_qc_r3_b = make_qc(3, block_b);
        hstate
            .advance_round(4, Some(higher_qc_r3_b), &model)
            .unwrap();
        assert_eq!(hstate.current_round, 4);
        assert_eq!(hstate.locked_round, Some(3));
        assert_eq!(hstate.locked_hash, Some(block_b));
    }

    #[test]
    fn domain_separation_isolates_all_consensus_message_digests() {
        let chain_id = test_chain_id();
        let kp = KeyPair::generate();
        let addr = kp.public_key().derive_address();
        let hash = Hash256::from_bytes([0x42; 32]);

        let vote_digest = ConsensusVote {
            chain_id: chain_id.clone(),
            height: 7,
            round: 1,
            phase: VotePhase::Prepare,
            block_hash: hash,
            voter: addr,
        }
        .signing_digest()
        .unwrap();

        let prop_digest = BlockProposal {
            chain_id: chain_id.clone(),
            height: 7,
            round: 1,
            block_hash: hash,
            proposer: addr,
            justification_qc: None,
        }
        .signing_digest()
        .unwrap();

        let vc_digest = ViewChangeMessage {
            chain_id: chain_id.clone(),
            height: 7,
            new_round: 1,
            highest_qc: None,
            sender: addr,
        }
        .signing_digest()
        .unwrap();

        let nv_digest = NewViewMessage {
            chain_id,
            height: 7,
            new_round: 1,
            proposer: addr,
            selected_qc: None,
            view_changes: Vec::new(),
        }
        .signing_digest()
        .unwrap();

        let digests = BTreeSet::from([vote_digest, prop_digest, vc_digest, nv_digest]);
        assert_eq!(
            digests.len(),
            4,
            "every consensus envelope type must produce a distinct domain-separated digest"
        );
    }

    #[test]
    fn height_state_records_equivocation_after_lock_and_excludes_voter() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let mut hstate = HeightConsensusState::new(chain_id.clone(), 500);
        let block_a = Hash256::from_bytes([0xaa; 32]);
        let block_b = Hash256::from_bytes([0xbb; 32]);

        for kp in &keys[0..3] {
            let vote = signed_vote(&chain_id, 500, 0, VotePhase::Prepare, block_a, kp);
            hstate.record_vote(&model, vote).unwrap();
        }
        assert_eq!(hstate.locked_hash, Some(block_a));

        // Conflicting vote from a validator who already voted for block_a MUST record evidence
        let conflict = signed_vote(&chain_id, 500, 0, VotePhase::Prepare, block_b, &keys[0]);
        assert_eq!(
            hstate.record_vote(&model, conflict).unwrap_err(),
            ConsensusError::EquivocationDetected
        );
        assert_eq!(hstate.round_state.evidence_count(), 1);
        assert!(hstate.round_state.evidence()[0].verify(&chain_id).is_ok());
        assert_eq!(
            hstate
                .round_state
                .vote_power_for(&model, VotePhase::Prepare, block_a)
                .unwrap(),
            2
        );
    }

    #[test]
    fn height_state_from_bytes_rejects_oversized_payload() {
        let oversized = vec![0u8; MAX_HEIGHT_STATE_BYTES as usize + 1];
        assert!(matches!(
            HeightConsensusState::from_bytes(&oversized),
            Err(ConsensusError::Serialization(_))
        ));
    }

    #[test]
    fn qc_verify_excluding_rejects_known_equivocator() {
        let chain_id = test_chain_id();
        let (model, keys) = sample_validators_and_keys(4);
        let block_hash = Hash256::from_bytes([0xcd; 32]);
        let votes: Vec<SignedConsensusVote> = keys[0..3]
            .iter()
            .map(|kp| signed_vote(&chain_id, 12, 0, VotePhase::Prepare, block_hash, kp))
            .collect();
        let qc = QuorumCertificate {
            chain_id: chain_id.clone(),
            height: 12,
            round: 0,
            phase: VotePhase::Prepare,
            block_hash,
            votes,
        };
        assert!(qc.verify(&chain_id, &model).is_ok());

        let excluded = BTreeSet::from([keys[0].public_key().derive_address()]);
        assert_eq!(
            qc.verify_excluding(&chain_id, &model, &excluded),
            Err(ConsensusError::EquivocationDetected)
        );
    }
}
