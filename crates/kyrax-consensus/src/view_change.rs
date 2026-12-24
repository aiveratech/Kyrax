//! # kyrax-consensus::view_change
//!
//! Multi-round block proposal, view-change protocol messages, and deterministic round timeout driver:
//! - `BlockProposal` / `SignedProposal`: deterministic round-robin proposer's signed proposal bound
//!   to `(chain_id, height, round, block_hash, justification_qc)`.
//! - `ViewChangeMessage` / `SignedViewChange`: validator requests transition to `new_round`,
//!   carrying its highest verified `Prepare` `QuorumCertificate`.
//! - `NewViewMessage` / `SignedNewView`: deterministic leader for `new_round` aggregates a
//!   strict `> 2/3` quorum of `SignedViewChange` messages and MUST select the highest-round
//!   `Prepare` QC reported in that quorum (prevents malicious leaders from hiding active locks).
//! - `RoundTimeoutDriver`: exponential backoff timeout schedule for stalled rounds.
//!
//! Mathematical Lock Replacement Invariant (under `f < n/3` Byzantine power):
//! A lock `(locked_hash, locked_round)` may be replaced ONLY when a cryptographically verified
//! `Prepare` QC with `qc.round > locked_round` and `qc.round < new_round` is presented.

use crate::{ConsensusError, HeightConsensusState, QuorumCertificate, QuorumModel, VotePhase};
use kyrax_cryptography::{sha256_domain, DigitalSignature, KeyPair, PublicKey};
use kyrax_types::{Address, BlockHeight, ChainId, Hash256, Round};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// Unsigned block proposal bound to a specific `(chain_id, height, round)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockProposal {
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub round: Round,
    pub block_hash: Hash256,
    pub proposer: Address,
    pub justification_qc: Option<QuorumCertificate>,
}

impl BlockProposal {
    pub fn signing_digest(&self) -> Result<Hash256, ConsensusError> {
        let bytes =
            bincode::serialize(self).map_err(|e| ConsensusError::Serialization(e.to_string()))?;
        Ok(sha256_domain(b"KYRAX_BLOCK_PROPOSAL_V1", &bytes))
    }
}

/// Ed25519-signed block proposal verified against the deterministic round proposer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedProposal {
    pub proposal: BlockProposal,
    pub proposer_public_key: PublicKey,
    pub signature: DigitalSignature,
}

impl fmt::Debug for SignedProposal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedProposal")
            .field("proposal", &self.proposal)
            .field("proposer_public_key", &self.proposer_public_key)
            .field("signature", &"[64-byte Ed25519]")
            .finish()
    }
}

impl SignedProposal {
    pub fn sign_with(proposal: BlockProposal, keypair: &KeyPair) -> Result<Self, ConsensusError> {
        let proposer_public_key = keypair.public_key();
        if proposer_public_key.derive_address() != proposal.proposer {
            return Err(ConsensusError::VoterAddressMismatch);
        }
        let digest = proposal.signing_digest()?;
        let signature = keypair.sign(digest.as_bytes());
        Ok(Self {
            proposal,
            proposer_public_key,
            signature,
        })
    }

    pub fn verify(
        &self,
        expected_chain_id: &ChainId,
        model: &QuorumModel,
    ) -> Result<(), ConsensusError> {
        if &self.proposal.chain_id != expected_chain_id {
            return Err(ConsensusError::ChainIdMismatch);
        }
        if self.proposer_public_key.derive_address() != self.proposal.proposer {
            return Err(ConsensusError::VoterAddressMismatch);
        }
        let expected_proposer =
            model.select_proposer_round_robin(self.proposal.height, self.proposal.round)?;
        if self.proposal.proposer != expected_proposer {
            return Err(ConsensusError::InvalidNewViewProposer);
        }
        let digest = self.proposal.signing_digest()?;
        self.proposer_public_key
            .verify(digest.as_bytes(), &self.signature)
            .map_err(|_| ConsensusError::InvalidSignature)?;

        if let Some(qc) = &self.proposal.justification_qc {
            qc.verify(expected_chain_id, model)?;
            if qc.height != self.proposal.height
                || qc.phase != VotePhase::Prepare
                || qc.round >= self.proposal.round
                || qc.block_hash != self.proposal.block_hash
            {
                return Err(ConsensusError::InvalidQuorumCertificate);
            }
        }
        Ok(())
    }
}

/// Unsigned `ViewChange` vote requesting advance to `(height, new_round)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewChangeMessage {
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub new_round: Round,
    pub highest_qc: Option<QuorumCertificate>,
    pub sender: Address,
}

impl ViewChangeMessage {
    pub fn signing_digest(&self) -> Result<Hash256, ConsensusError> {
        let bytes =
            bincode::serialize(self).map_err(|e| ConsensusError::Serialization(e.to_string()))?;
        Ok(sha256_domain(b"KYRAX_VIEW_CHANGE_V1", &bytes))
    }
}

/// Ed25519-signed `ViewChange` envelope.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedViewChange {
    pub message: ViewChangeMessage,
    pub sender_public_key: PublicKey,
    pub signature: DigitalSignature,
}

impl fmt::Debug for SignedViewChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedViewChange")
            .field("message", &self.message)
            .field("sender_public_key", &self.sender_public_key)
            .field("signature", &"[64-byte Ed25519]")
            .finish()
    }
}

impl SignedViewChange {
    pub fn sign_with(
        message: ViewChangeMessage,
        keypair: &KeyPair,
    ) -> Result<Self, ConsensusError> {
        let sender_public_key = keypair.public_key();
        if sender_public_key.derive_address() != message.sender {
            return Err(ConsensusError::VoterAddressMismatch);
        }
        let digest = message.signing_digest()?;
        let signature = keypair.sign(digest.as_bytes());
        Ok(Self {
            message,
            sender_public_key,
            signature,
        })
    }

    pub fn verify(
        &self,
        expected_chain_id: &ChainId,
        model: &QuorumModel,
    ) -> Result<(), ConsensusError> {
        if &self.message.chain_id != expected_chain_id {
            return Err(ConsensusError::ChainIdMismatch);
        }
        if self.sender_public_key.derive_address() != self.message.sender {
            return Err(ConsensusError::VoterAddressMismatch);
        }
        if model.active_power_of(&self.message.sender) == 0 {
            return Err(ConsensusError::UnknownValidator);
        }
        let digest = self.message.signing_digest()?;
        self.sender_public_key
            .verify(digest.as_bytes(), &self.signature)
            .map_err(|_| ConsensusError::InvalidSignature)?;

        if let Some(qc) = &self.message.highest_qc {
            qc.verify(expected_chain_id, model)?;
            if qc.height != self.message.height
                || qc.phase != VotePhase::Prepare
                || qc.round >= self.message.new_round
            {
                return Err(ConsensusError::InvalidQuorumCertificate);
            }
        }
        Ok(())
    }
}

/// Unsigned `NewView` certificate assembled by the deterministic proposer of `new_round`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewViewMessage {
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub new_round: Round,
    pub proposer: Address,
    pub selected_qc: Option<QuorumCertificate>,
    pub view_changes: Vec<SignedViewChange>,
}

impl NewViewMessage {
    pub fn signing_digest(&self) -> Result<Hash256, ConsensusError> {
        let bytes =
            bincode::serialize(self).map_err(|e| ConsensusError::Serialization(e.to_string()))?;
        Ok(sha256_domain(b"KYRAX_NEW_VIEW_V1", &bytes))
    }
}

/// Ed25519-signed `NewView` envelope justifying a round transition.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedNewView {
    pub message: NewViewMessage,
    pub proposer_public_key: PublicKey,
    pub signature: DigitalSignature,
}

impl fmt::Debug for SignedNewView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedNewView")
            .field("message", &self.message)
            .field("proposer_public_key", &self.proposer_public_key)
            .field("signature", &"[64-byte Ed25519]")
            .finish()
    }
}

impl SignedNewView {
    /// Selects the highest-round `Prepare` QC across `view_changes` (rejecting conflicts
    /// at the same round) and signs the resulting `NewView` as the round's proposer.
    pub fn build_and_sign(
        chain_id: ChainId,
        height: BlockHeight,
        new_round: Round,
        view_changes: Vec<SignedViewChange>,
        proposer_key: &KeyPair,
        model: &QuorumModel,
    ) -> Result<Self, ConsensusError> {
        let selected_qc = select_highest_qc(&chain_id, height, new_round, &view_changes, model)?;
        let proposer_public_key = proposer_key.public_key();
        let proposer = proposer_public_key.derive_address();
        let message = NewViewMessage {
            chain_id: chain_id.clone(),
            height,
            new_round,
            proposer,
            selected_qc,
            view_changes,
        };
        let digest = message.signing_digest()?;
        let signature = proposer_key.sign(digest.as_bytes());
        let signed = Self {
            message,
            proposer_public_key,
            signature,
        };
        signed.verify(&chain_id, model)?;
        Ok(signed)
    }

    /// Strictly verifies proposer identity, signature, `> 2/3` unique `ViewChange` quorum,
    /// and that `selected_qc` matches the highest verified `Prepare` QC in `view_changes`.
    pub fn verify(
        &self,
        expected_chain_id: &ChainId,
        model: &QuorumModel,
    ) -> Result<(), ConsensusError> {
        if &self.message.chain_id != expected_chain_id {
            return Err(ConsensusError::ChainIdMismatch);
        }
        if self.proposer_public_key.derive_address() != self.message.proposer {
            return Err(ConsensusError::VoterAddressMismatch);
        }
        let expected_proposer =
            model.select_proposer_round_robin(self.message.height, self.message.new_round)?;
        if self.message.proposer != expected_proposer {
            return Err(ConsensusError::InvalidNewViewProposer);
        }
        let digest = self.message.signing_digest()?;
        self.proposer_public_key
            .verify(digest.as_bytes(), &self.signature)
            .map_err(|_| ConsensusError::InvalidSignature)?;

        let expected_qc = select_highest_qc(
            expected_chain_id,
            self.message.height,
            self.message.new_round,
            &self.message.view_changes,
            model,
        )?;
        if self.message.selected_qc != expected_qc {
            return Err(ConsensusError::InvalidNewViewSelection);
        }
        Ok(())
    }
}

pub fn select_highest_qc(
    expected_chain_id: &ChainId,
    height: BlockHeight,
    new_round: Round,
    view_changes: &[SignedViewChange],
    model: &QuorumModel,
) -> Result<Option<QuorumCertificate>, ConsensusError> {
    let mut seen = BTreeSet::new();
    let mut power = 0u128;
    let mut highest: Option<QuorumCertificate> = None;

    for vc in view_changes {
        vc.verify(expected_chain_id, model)?;
        if vc.message.height != height || vc.message.new_round != new_round {
            return Err(ConsensusError::InvalidQuorumCertificate);
        }
        if !seen.insert(vc.message.sender) {
            return Err(ConsensusError::DuplicateVoteInCertificate);
        }
        power = power
            .checked_add(u128::from(model.active_power_of(&vc.message.sender)))
            .ok_or(ConsensusError::VotingPowerOverflow)?;

        if let Some(qc) = &vc.message.highest_qc {
            match &highest {
                None => highest = Some(qc.clone()),
                Some(curr) if qc.round > curr.round => highest = Some(qc.clone()),
                Some(curr) if qc.round == curr.round && qc.block_hash != curr.block_hash => {
                    return Err(ConsensusError::SafetyInvariantViolation);
                }
                _ => {}
            }
        }
    }

    let threshold = model.supermajority_threshold()?;
    if power < threshold {
        return Err(ConsensusError::InsufficientQuorumPower);
    }
    Ok(highest)
}

/// Deterministic exponential-backoff timeout driver for consensus rounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundTimeoutDriver {
    pub base_timeout_ms: u64,
    pub max_backoff_shift: u32,
    pub current_round: Round,
    pub round_started_at_ms: u64,
}

impl RoundTimeoutDriver {
    pub fn new(base_timeout_ms: u64, max_backoff_shift: u32, started_at_ms: u64) -> Self {
        Self {
            base_timeout_ms: base_timeout_ms.max(1),
            max_backoff_shift,
            current_round: 0,
            round_started_at_ms: started_at_ms,
        }
    }

    /// Timeout duration for `round` using saturating exponential backoff.
    pub fn timeout_duration_ms(&self, round: Round) -> u64 {
        let shift = round.min(u64::from(self.max_backoff_shift)) as u32;
        let factor = 1u64.checked_shl(shift).unwrap_or(u64::MAX);
        self.base_timeout_ms.saturating_mul(factor)
    }

    pub fn is_expired(&self, now_ms: u64) -> bool {
        let elapsed = now_ms.saturating_sub(self.round_started_at_ms);
        elapsed >= self.timeout_duration_ms(self.current_round)
    }

    /// Resets the timer upon entering a new round.
    pub fn enter_round(&mut self, round: Round, now_ms: u64) {
        self.current_round = round;
        self.round_started_at_ms = now_ms;
    }

    /// If the current round timed out at `now_ms`, returns `Some(current_round + 1)`.
    pub fn triggered_next_round(&self, now_ms: u64) -> Option<Round> {
        if self.is_expired(now_ms) {
            self.current_round.checked_add(1)
        } else {
            None
        }
    }
}

impl HeightConsensusState {
    /// Verifies a `SignedNewView` quorum proof and safely advances to `new_round`,
    /// preserving or legally upgrading the active lock.
    pub fn apply_new_view(
        &mut self,
        new_view: SignedNewView,
        model: &QuorumModel,
    ) -> Result<(), ConsensusError> {
        new_view.verify(&self.chain_id, model)?;
        if new_view.message.height != self.height {
            return Err(ConsensusError::WrongHeightOrRound);
        }
        self.advance_round(
            new_view.message.new_round,
            new_view.message.selected_qc,
            model,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ConsensusVote, SignedConsensusVote, ValidatorInfo};

    fn setup(count: usize) -> (ChainId, QuorumModel, Vec<KeyPair>) {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let keys: Vec<KeyPair> = (0..count).map(|_| KeyPair::generate()).collect();
        let model = QuorumModel::new(
            keys.iter()
                .map(|kp| ValidatorInfo {
                    address: kp.public_key().derive_address(),
                    voting_power: 1,
                    active: true,
                })
                .collect(),
        )
        .unwrap();
        (chain_id, model, keys)
    }

    fn make_prepare_qc(
        chain_id: &ChainId,
        keys: &[KeyPair],
        height: BlockHeight,
        round: Round,
        hash: Hash256,
    ) -> QuorumCertificate {
        let votes = keys[0..3]
            .iter()
            .map(|kp| {
                SignedConsensusVote::sign_with(
                    ConsensusVote {
                        chain_id: chain_id.clone(),
                        height,
                        round,
                        phase: VotePhase::Prepare,
                        block_hash: hash,
                        voter: kp.public_key().derive_address(),
                    },
                    kp,
                )
                .unwrap()
            })
            .collect();
        QuorumCertificate {
            chain_id: chain_id.clone(),
            height,
            round,
            phase: VotePhase::Prepare,
            block_hash: hash,
            votes,
        }
    }

    fn find_proposer_key<'a>(
        model: &QuorumModel,
        keys: &'a [KeyPair],
        height: BlockHeight,
        round: Round,
    ) -> (&'a KeyPair, &'a KeyPair) {
        let expected = model.select_proposer_round_robin(height, round).unwrap();
        let proposer = keys
            .iter()
            .find(|k| k.public_key().derive_address() == expected)
            .unwrap();
        let other = keys
            .iter()
            .find(|k| k.public_key().derive_address() != expected)
            .unwrap();
        (proposer, other)
    }

    #[test]
    fn new_view_selects_highest_qc_and_rejects_hidden_lock_or_wrong_proposer() {
        let (chain_id, model, keys) = setup(4);
        let height = 50;
        let new_round = 3;
        let block_a = Hash256::from_bytes([0xaa; 32]);
        let block_b = Hash256::from_bytes([0xbb; 32]);
        let qc_r0 = make_prepare_qc(&chain_id, &keys, height, 0, block_a);
        let qc_r2 = make_prepare_qc(&chain_id, &keys, height, 2, block_b);

        let vcs = vec![
            SignedViewChange::sign_with(
                ViewChangeMessage {
                    chain_id: chain_id.clone(),
                    height,
                    new_round,
                    highest_qc: None,
                    sender: keys[0].public_key().derive_address(),
                },
                &keys[0],
            )
            .unwrap(),
            SignedViewChange::sign_with(
                ViewChangeMessage {
                    chain_id: chain_id.clone(),
                    height,
                    new_round,
                    highest_qc: Some(qc_r0),
                    sender: keys[1].public_key().derive_address(),
                },
                &keys[1],
            )
            .unwrap(),
            SignedViewChange::sign_with(
                ViewChangeMessage {
                    chain_id: chain_id.clone(),
                    height,
                    new_round,
                    highest_qc: Some(qc_r2.clone()),
                    sender: keys[2].public_key().derive_address(),
                },
                &keys[2],
            )
            .unwrap(),
        ];

        let (proposer, impostor) = find_proposer_key(&model, &keys, height, new_round);

        // Wrong proposer rejected
        assert_eq!(
            SignedNewView::build_and_sign(
                chain_id.clone(),
                height,
                new_round,
                vcs.clone(),
                impostor,
                &model
            )
            .err(),
            Some(ConsensusError::InvalidNewViewProposer)
        );

        // Malicious proposer hiding qc_r2 by setting selected_qc = None MUST fail verify()
        let mut hidden = SignedNewView::build_and_sign(
            chain_id.clone(),
            height,
            new_round,
            vcs.clone(),
            proposer,
            &model,
        )
        .unwrap();
        hidden.message.selected_qc = None;
        let digest = hidden.message.signing_digest().unwrap();
        hidden.signature = proposer.sign(digest.as_bytes());
        assert_eq!(
            hidden.verify(&chain_id, &model),
            Err(ConsensusError::InvalidNewViewSelection)
        );

        // Legitimate NewView picks qc_r2 and updates HeightConsensusState safely
        let valid_nv = SignedNewView::build_and_sign(
            chain_id.clone(),
            height,
            new_round,
            vcs,
            proposer,
            &model,
        )
        .unwrap();
        let mut hstate = HeightConsensusState::new(chain_id, height);
        hstate.apply_new_view(valid_nv, &model).unwrap();
        assert_eq!(hstate.current_round, 3);
        assert_eq!(hstate.locked_round, Some(2));
        assert_eq!(hstate.locked_hash, Some(block_b));
        assert_eq!(hstate.locked_qc, Some(qc_r2));
    }

    #[test]
    fn timeout_driver_applies_bounded_exponential_backoff() {
        let mut driver = RoundTimeoutDriver::new(1_000, 3, 10_000);
        assert_eq!(driver.timeout_duration_ms(0), 1_000);
        assert_eq!(driver.timeout_duration_ms(1), 2_000);
        assert_eq!(driver.timeout_duration_ms(2), 4_000);
        assert_eq!(driver.timeout_duration_ms(3), 8_000);
        // Capped at max_backoff_shift = 3
        assert_eq!(driver.timeout_duration_ms(10), 8_000);
        assert_eq!(driver.triggered_next_round(10_999), None);
        assert_eq!(driver.triggered_next_round(11_000), Some(1));

        driver.enter_round(1, 11_000);
        assert!(!driver.is_expired(12_999));
        assert_eq!(driver.triggered_next_round(13_000), Some(2));
    }
}
