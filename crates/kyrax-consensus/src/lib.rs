//! # kyrax-consensus
//!
//! IMPORTANT WARNING:
//! The original KYRAX consensus protocol is currently in Phase 2 RESEARCH.
//! No unproven algorithm in this crate may secure real economic value or Mainnet assets.
//!
//! Phase 2 additions:
//! - `EquivocationEvidence` capturing provable double-voting conflicts
//! - `ConsensusRoundState` modeling the locked-block rule across Prepare/PreCommit/Commit
//! - Deterministic round-robin proposer selection baseline (to be compared against VRF in later research)

use kyrax_types::{Address, BlockHeight, Hash256, Round};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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

/// Signed consensus vote envelope (signature verification occurs at outer boundary).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsensusVote {
    pub height: BlockHeight,
    pub round: Round,
    pub phase: VotePhase,
    pub block_hash: Hash256,
    pub voter: Address,
}

/// Provable record of a validator casting two distinct votes for the same `(height, round, phase)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquivocationEvidence {
    pub first_vote: ConsensusVote,
    pub conflicting_vote: ConsensusVote,
}

/// Trait defining the future KYRAX original consensus engine interface.
pub trait ConsensusEngine: Send + Sync {
    fn select_proposer(&self, height: BlockHeight, round: Round) -> Result<Address, ConsensusError>;
    fn quorum_threshold(&self) -> Result<u64, ConsensusError>;
    fn is_finalized(&self, height: BlockHeight, block_hash: Hash256, vote_power: u64) -> bool;
}

/// Reference partial-synchrony quorum calculator using strict > 2/3 voting power rule.
pub struct QuorumModel {
    pub validators: Vec<ValidatorInfo>,
}

impl QuorumModel {
    pub fn total_active_power(&self) -> u64 {
        self.validators
            .iter()
            .filter(|v| v.active)
            .map(|v| v.voting_power)
            .sum()
    }

    /// Strict supermajority threshold: floor(2 * total / 3) + 1.
    /// Ensures any two quorums intersect in at least one honest validator when f < n/3.
    pub fn supermajority_threshold(&self) -> Result<u64, ConsensusError> {
        let total = self.total_active_power();
        if total == 0 {
            return Err(ConsensusError::EmptyValidatorSet);
        }
        Ok((total.saturating_mul(2) / 3).saturating_add(1))
    }

    /// Baseline deterministic proposer selector over active validators.
    /// Future research compares this against VRF-weighted leader election.
    pub fn select_proposer_round_robin(
        &self,
        height: BlockHeight,
        round: Round,
    ) -> Result<Address, ConsensusError> {
        let active: Vec<&ValidatorInfo> = self.validators.iter().filter(|v| v.active).collect();
        if active.is_empty() {
            return Err(ConsensusError::EmptyValidatorSet);
        }
        let idx = (height.saturating_add(round) as usize) % active.len();
        Ok(active[idx].address)
    }

    /// Lookup voting power for an active validator.
    pub fn active_power_of(&self, addr: &Address) -> u64 {
        self.validators
            .iter()
            .find(|v| v.active && &v.address == addr)
            .map(|v| v.voting_power)
            .unwrap_or(0)
    }

    /// Detects double-signing equivocation: same voter, same height/round/phase, distinct block hashes.
    pub fn detect_equivocation(a: &ConsensusVote, b: &ConsensusVote) -> bool {
        a.voter == b.voter
            && a.height == b.height
            && a.round == b.round
            && a.phase == b.phase
            && a.block_hash != b.block_hash
    }
}

/// Phase 2 state-machine tracking a single height/round with locked-block safety checks.
pub struct ConsensusRoundState {
    pub height: BlockHeight,
    pub round: Round,
    pub locked_hash: Option<Hash256>,
    pub finalized_hash: Option<Hash256>,
    votes: BTreeMap<(VotePhase, Address), ConsensusVote>,
    pub evidence: Vec<EquivocationEvidence>,
}

impl ConsensusRoundState {
    pub fn new(height: BlockHeight, round: Round) -> Self {
        Self {
            height,
            round,
            locked_hash: None,
            finalized_hash: None,
            votes: BTreeMap::new(),
            evidence: Vec::new(),
        }
    }

    /// Records a vote, checks for equivocation, enforces the locked-block rule,
    /// and updates `locked_hash` (on Prepare quorum) or `finalized_hash` (on Commit quorum).
    pub fn record_vote(
        &mut self,
        model: &QuorumModel,
        vote: ConsensusVote,
    ) -> Result<(), ConsensusError> {
        if vote.height != self.height || vote.round != self.round {
            return Err(ConsensusError::WrongHeightOrRound);
        }
        let voter_power = model.active_power_of(&vote.voter);
        if voter_power == 0 {
            return Err(ConsensusError::UnknownValidator);
        }

        // Reject conflicting votes and emit provable EquivocationEvidence
        let key = (vote.phase, vote.voter);
        if let Some(existing) = self.votes.get(&key) {
            if QuorumModel::detect_equivocation(existing, &vote) {
                self.evidence.push(EquivocationEvidence {
                    first_vote: existing.clone(),
                    conflicting_vote: vote,
                });
                return Err(ConsensusError::EquivocationDetected);
            }
            return Ok(()); // Idempotent duplicate
        }

        // Locked-block rule: once locked during Prepare quorum, reject PreCommit/Commit for another hash
        if vote.phase != VotePhase::Prepare {
            if let Some(locked) = self.locked_hash {
                if vote.block_hash != locked {
                    return Err(ConsensusError::LockedBlockViolation);
                }
            }
        }

        let target_hash = vote.block_hash;
        let phase = vote.phase;
        self.votes.insert(key, vote);

        let threshold = model.supermajority_threshold()?;
        let tallied = self.vote_power_for(model, phase, target_hash);
        if tallied >= threshold {
            match phase {
                VotePhase::Prepare => {
                    if self.locked_hash.is_none() {
                        self.locked_hash = Some(target_hash);
                    }
                }
                VotePhase::PreCommit => {
                    // Ready for Commit phase
                }
                VotePhase::Commit => {
                    if let Some(prev) = self.finalized_hash {
                        if prev != target_hash {
                            return Err(ConsensusError::SafetyInvariantViolation);
                        }
                    }
                    self.finalized_hash = Some(target_hash);
                }
            }
        }

        Ok(())
    }

    pub fn vote_power_for(&self, model: &QuorumModel, phase: VotePhase, hash: Hash256) -> u64 {
        self.votes
            .iter()
            .filter(|((p, _), v)| *p == phase && v.block_hash == hash)
            .map(|((_, addr), _)| model.active_power_of(addr))
            .sum()
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConsensusError {
    #[error("validator set has zero active voting power")]
    EmptyValidatorSet,
    #[error("vote height or round does not match current state machine")]
    WrongHeightOrRound,
    #[error("voter is not an active validator in the quorum set")]
    UnknownValidator,
    #[error("equivocation detected for validator")]
    EquivocationDetected,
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

    fn sample_model() -> QuorumModel {
        QuorumModel {
            validators: (0..4u8)
                .map(|i| ValidatorInfo {
                    address: Address::from_bytes([i + 1; 32]),
                    voting_power: 1,
                    active: true,
                })
                .collect(),
        }
    }

    #[test]
    fn supermajority_threshold_matches_bft_bound() {
        assert_eq!(sample_model().supermajority_threshold().unwrap(), 3);
    }

    #[test]
    fn detects_byzantine_equivocation_and_stores_evidence() {
        let model = sample_model();
        let mut round = ConsensusRoundState::new(10, 0);
        let voter = model.validators[0].address;
        let h1 = Hash256::from_bytes([1u8; 32]);
        let h2 = Hash256::from_bytes([2u8; 32]);

        round
            .record_vote(
                &model,
                ConsensusVote {
                    height: 10,
                    round: 0,
                    phase: VotePhase::Prepare,
                    block_hash: h1,
                    voter,
                },
            )
            .unwrap();

        let err = round
            .record_vote(
                &model,
                ConsensusVote {
                    height: 10,
                    round: 0,
                    phase: VotePhase::Prepare,
                    block_hash: h2,
                    voter,
                },
            )
            .unwrap_err();
        assert_eq!(err, ConsensusError::EquivocationDetected);
        assert_eq!(round.evidence.len(), 1);
    }

    #[test]
    fn locks_on_prepare_quorum_and_finalizes_on_commit_quorum() {
        let model = sample_model();
        let mut round = ConsensusRoundState::new(42, 0);
        let block_a = Hash256::from_bytes([0xaa; 32]);
        let block_b = Hash256::from_bytes([0xbb; 32]);

        for i in 0..3 {
            round
                .record_vote(
                    &model,
                    ConsensusVote {
                        height: 42,
                        round: 0,
                        phase: VotePhase::Prepare,
                        block_hash: block_a,
                        voter: model.validators[i].address,
                    },
                )
                .unwrap();
        }
        assert_eq!(round.locked_hash, Some(block_a));

        // Conflicting PreCommit MUST be rejected once locked on block_a
        let err = round
            .record_vote(
                &model,
                ConsensusVote {
                    height: 42,
                    round: 0,
                    phase: VotePhase::PreCommit,
                    block_hash: block_b,
                    voter: model.validators[3].address,
                },
            )
            .unwrap_err();
        assert_eq!(err, ConsensusError::LockedBlockViolation);

        // Commit quorum finalizes block_a
        for i in 0..3 {
            round
                .record_vote(
                    &model,
                    ConsensusVote {
                        height: 42,
                        round: 0,
                        phase: VotePhase::Commit,
                        block_hash: block_a,
                        voter: model.validators[i].address,
                    },
                )
                .unwrap();
        }
        assert_eq!(round.finalized_hash, Some(block_a));
    }

    #[test]
    fn round_robin_proposer_cycles_deterministically() {
        let model = sample_model();
        assert_eq!(
            model.select_proposer_round_robin(0, 0).unwrap(),
            model.select_proposer_round_robin(4, 0).unwrap()
        );
    }
}
