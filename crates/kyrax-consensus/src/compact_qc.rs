//! # kyrax-consensus::compact_qc
//!
//! Compact `O(n)` wire structures preparing KYRAX for BLS12-381 aggregated quorum certificates
//! and linear-size `NewView` transitions (resolves audit findings `KYX-005` and `KYX-006`).
//!
//! **Cryptographic policy:**
//! This module does NOT implement custom cryptographic primitives. Actual BLS12-381 pairing
//! verification MUST be supplied through the [`BlsVerifier`] trait backed by an audited library
//! (recommended: `blst` with IETF `min_sig` DSTs and Proof-of-Possession against rogue-key
//! attacks). Ed25519 remains the standard for accounts, transactions, and P2P identity.

use crate::{ConsensusError, QuorumModel, VotePhase};
use kyrax_cryptography::sha256_domain;
use kyrax_types::{Address, BlockHeight, ChainId, Hash256, Round};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Fixed byte length of a compressed BLS12-381 G1 signature (`min_sig` mode).
pub const BLS_SIG_MIN_SIG_LEN: usize = 48;

/// Domain separation tag for aggregated BLS consensus vote signatures.
pub const DST_BLS_VOTE_V1: &[u8] = b"BLS_SIG_BLS12381G1_XMD:SHA-256_SSWU_RO_KYRAX_VOTE_V1_";

/// Domain separation tag for aggregated BLS view-change signatures.
pub const DST_BLS_VIEW_CHANGE_V1: &[u8] = b"BLS_SIG_BLS12381G1_XMD:SHA-256_SSWU_RO_KYRAX_VC_V1_";

/// Compact bit-packed signer set indexed over the canonical sorted active validator list
/// produced by [`QuorumModel::validators`]. Guarantees uniqueness by construction and
/// compresses signer identity overhead from `O(n * 32B)` to `ceil(n / 8)` bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignerBitmap {
    validator_count: u32,
    bytes: Vec<u8>,
}

impl SignerBitmap {
    /// Creates an empty bitmap covering `validator_count` active validators.
    pub fn empty(validator_count: usize) -> Result<Self, ConsensusError> {
        let count_u32 =
            u32::try_from(validator_count).map_err(|_| ConsensusError::VotingPowerOverflow)?;
        let byte_len = validator_count.div_ceil(8);
        Ok(Self {
            validator_count: count_u32,
            bytes: vec![0u8; byte_len],
        })
    }

    /// Sets the signer bit at `index`. Returns `Err(InvalidQuorumCertificate)` if out of bounds.
    pub fn set(&mut self, index: usize) -> Result<(), ConsensusError> {
        if index >= self.validator_count as usize {
            return Err(ConsensusError::InvalidQuorumCertificate);
        }
        let byte_idx = index / 8;
        let bit_idx = index % 8;
        self.bytes[byte_idx] |= 1u8 << bit_idx;
        Ok(())
    }

    /// Returns `true` if `index` is set inside bounds.
    pub fn is_set(&self, index: usize) -> bool {
        if index >= self.validator_count as usize {
            return false;
        }
        let byte_idx = index / 8;
        let bit_idx = index % 8;
        (self.bytes[byte_idx] & (1u8 << bit_idx)) != 0
    }

    /// Validates that `bytes` has exact length and zero unused trailing bits.
    pub fn validate_canonical(&self) -> Result<(), ConsensusError> {
        let count = self.validator_count as usize;
        let expected_len = count.div_ceil(8);
        if self.bytes.len() != expected_len {
            return Err(ConsensusError::InvalidQuorumCertificate);
        }
        let rem = count % 8;
        if rem != 0 {
            let mask = !((1u8 << rem) - 1);
            if self.bytes.last().is_some_and(|&b| (b & mask) != 0) {
                return Err(ConsensusError::InvalidQuorumCertificate);
            }
        }
        Ok(())
    }

    /// Returns the number of signers set in this bitmap.
    pub fn count_ones(&self) -> usize {
        self.bytes.iter().map(|b| b.count_ones() as usize).sum()
    }

    /// Iterates over all set validator indices in ascending order.
    pub fn iter_set(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.validator_count as usize).filter(|&i| self.is_set(i))
    }

    /// Encoded byte length of the bitmap payload.
    pub fn byte_len(&self) -> usize {
        self.bytes.len()
    }
}

/// Fixed 48-byte compressed BLS12-381 signature placeholder (`min_sig` mode).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AggregatedBlsSignature(pub [u8; BLS_SIG_MIN_SIG_LEN]);

impl std::fmt::Debug for AggregatedBlsSignature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AggregatedBlsSignature([48-byte BLS12-381])")
    }
}

impl Serialize for AggregatedBlsSignature {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for AggregatedBlsSignature {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SigVisitor;
        impl<'de> serde::de::Visitor<'de> for SigVisitor {
            type Value = AggregatedBlsSignature;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "exactly {BLS_SIG_MIN_SIG_LEN} BLS12-381 signature bytes")
            }
            fn visit_bytes<E: serde::de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
                let arr: [u8; BLS_SIG_MIN_SIG_LEN] = v
                    .try_into()
                    .map_err(|_| E::invalid_length(v.len(), &self))?;
                Ok(AggregatedBlsSignature(arr))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out = [0u8; BLS_SIG_MIN_SIG_LEN];
                for (i, slot) in out.iter_mut().enumerate() {
                    *slot = seq
                        .next_element()?
                        .ok_or_else(|| serde::de::Error::invalid_length(i, &self))?;
                }
                if seq.next_element::<u8>()?.is_some() {
                    return Err(serde::de::Error::invalid_length(
                        BLS_SIG_MIN_SIG_LEN + 1,
                        &self,
                    ));
                }
                Ok(AggregatedBlsSignature(out))
            }
        }
        deserializer.deserialize_bytes(SigVisitor)
    }
}

/// Audited BLS12-381 verification boundary. Implementations MUST use a vetted library
/// (e.g. `blst`) and a registry whose validator public keys have passed Proof-of-Possession
/// verification. This trait is an integration seam, not a cryptographic implementation.
pub trait BlsVerifier: Send + Sync {
    /// Verifies that `agg_sig` is a valid fast-aggregate signature over `message`
    /// under the exact set of validator addresses `signers` using domain separation tag `dst`.
    fn verify_fast_aggregate(
        &self,
        signers: &[Address],
        message: &[u8],
        agg_sig: &AggregatedBlsSignature,
        dst: &[u8],
    ) -> Result<(), ConsensusError>;
}

/// Constant-signature-size `QuorumCertificate` replacing `Vec<SignedConsensusVote>`.
/// Wire size scales as `O(n / 8)` bytes instead of `O(n * 208B)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AggregatedQuorumCertificate {
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub round: Round,
    pub phase: VotePhase,
    pub block_hash: Hash256,
    pub signers: SignerBitmap,
    pub aggregated_signature: AggregatedBlsSignature,
}

impl AggregatedQuorumCertificate {
    /// Canonical domain-separated digest signed by every validator contributing to this QC.
    pub fn vote_digest(&self) -> Result<Hash256, ConsensusError> {
        let mut buf = Vec::with_capacity(128);
        let chain_bytes = self.chain_id.as_str().as_bytes();
        buf.extend_from_slice(&(chain_bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(chain_bytes);
        buf.extend_from_slice(&self.height.to_le_bytes());
        buf.extend_from_slice(&self.round.to_le_bytes());
        buf.push(match self.phase {
            VotePhase::Prepare => 0,
            VotePhase::PreCommit => 1,
            VotePhase::Commit => 2,
        });
        buf.extend_from_slice(self.block_hash.as_bytes());
        Ok(sha256_domain(b"KYRAX_BLS_VOTE_V1", &buf))
    }

    /// Strictly verifies bitmap canonicality, active validator membership, exclusion of any
    /// known equivocators (`excluded_equivocators`, addressing `KYX-005`), strict `> 2/3`
    /// voting power (`Q = floor(2W/3) + 1`), and the aggregated BLS12-381 signature.
    pub fn verify(
        &self,
        expected_chain_id: &ChainId,
        model: &QuorumModel,
        excluded_equivocators: &BTreeSet<Address>,
        verifier: &dyn BlsVerifier,
    ) -> Result<(), ConsensusError> {
        if &self.chain_id != expected_chain_id {
            return Err(ConsensusError::ChainIdMismatch);
        }
        self.signers.validate_canonical()?;

        let active_validators: Vec<_> = model.validators().filter(|v| v.active).collect();
        if self.signers.validator_count as usize != active_validators.len() {
            return Err(ConsensusError::InvalidQuorumCertificate);
        }

        let mut signer_addrs = Vec::with_capacity(self.signers.count_ones());
        let mut tallied_power = 0u128;

        for idx in self.signers.iter_set() {
            let v = active_validators[idx];
            signer_addrs.push(v.address);
            if !excluded_equivocators.contains(&v.address) {
                tallied_power = tallied_power
                    .checked_add(u128::from(v.voting_power))
                    .ok_or(ConsensusError::VotingPowerOverflow)?;
            }
        }

        let threshold = model.supermajority_threshold()?;
        if tallied_power < threshold {
            return Err(ConsensusError::InsufficientQuorumPower);
        }

        let digest = self.vote_digest()?;
        verifier.verify_fast_aggregate(
            &signer_addrs,
            digest.as_bytes(),
            &self.aggregated_signature,
            DST_BLS_VOTE_V1,
        )
    }
}

/// Lightweight per-validator reference inside a [`CompactNewViewMessage`].
/// Replaces embedding a full `QuorumCertificate` inside every `SignedViewChange` (`O(n^2) -> O(n)`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactViewChangeRef {
    pub validator_index: u32,
    pub highest_qc_round: Option<Round>,
    pub highest_qc_hash: Option<Hash256>,
}

/// Linear-size `O(n)` `NewView` certificate carrying at most ONE verified
/// [`AggregatedQuorumCertificate`] (`selected_qc`) instead of `q` embedded QCs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactNewViewMessage {
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub new_round: Round,
    pub proposer: Address,
    pub selected_qc: Option<AggregatedQuorumCertificate>,
    pub view_change_signers: SignerBitmap,
    pub view_change_refs: Vec<CompactViewChangeRef>,
    pub aggregated_vc_signature: AggregatedBlsSignature,
}

impl CompactNewViewMessage {
    /// Verifies quorum power over `view_change_signers`, validates that no ref reports a higher
    /// QC round than `selected_qc` (prevents malicious leaders from hiding active locks),
    /// validates `selected_qc` if present, and checks the aggregated view-change signature.
    pub fn verify(
        &self,
        expected_chain_id: &ChainId,
        model: &QuorumModel,
        excluded_equivocators: &BTreeSet<Address>,
        verifier: &dyn BlsVerifier,
    ) -> Result<(), ConsensusError> {
        if &self.chain_id != expected_chain_id {
            return Err(ConsensusError::ChainIdMismatch);
        }
        let expected_proposer = model.select_proposer_round_robin(self.height, self.new_round)?;
        if self.proposer != expected_proposer {
            return Err(ConsensusError::InvalidNewViewProposer);
        }

        self.view_change_signers.validate_canonical()?;
        let active_validators: Vec<_> = model.validators().filter(|v| v.active).collect();
        if self.view_change_signers.validator_count as usize != active_validators.len() {
            return Err(ConsensusError::InvalidQuorumCertificate);
        }

        if let Some(qc) = &self.selected_qc {
            if qc.height != self.height
                || qc.phase != VotePhase::Prepare
                || qc.round >= self.new_round
            {
                return Err(ConsensusError::InvalidQuorumCertificate);
            }
            qc.verify(expected_chain_id, model, excluded_equivocators, verifier)?;
        }

        let selected_round = self.selected_qc.as_ref().map(|q| q.round);
        let selected_hash = self.selected_qc.as_ref().map(|q| q.block_hash);
        let mut seen_refs = BTreeSet::new();

        for vc_ref in &self.view_change_refs {
            let idx = vc_ref.validator_index as usize;
            if !self.view_change_signers.is_set(idx) || !seen_refs.insert(idx) {
                return Err(ConsensusError::InvalidNewViewSelection);
            }
            match (vc_ref.highest_qc_round, vc_ref.highest_qc_hash) {
                (None, None) => {}
                (Some(r), Some(h)) => {
                    if r >= self.new_round {
                        return Err(ConsensusError::InvalidQuorumCertificate);
                    }
                    if selected_round.is_none_or(|sr| r > sr) {
                        return Err(ConsensusError::InvalidNewViewSelection);
                    }
                    if selected_round == Some(r) && selected_hash != Some(h) {
                        return Err(ConsensusError::SafetyInvariantViolation);
                    }
                }
                _ => return Err(ConsensusError::InvalidNewViewSelection),
            }
        }

        if self.view_change_refs.len() != self.view_change_signers.count_ones() {
            return Err(ConsensusError::InvalidNewViewSelection);
        }

        let mut signer_addrs = Vec::with_capacity(self.view_change_signers.count_ones());
        let mut tallied_power = 0u128;
        for idx in self.view_change_signers.iter_set() {
            let v = active_validators[idx];
            signer_addrs.push(v.address);
            if !excluded_equivocators.contains(&v.address) {
                tallied_power = tallied_power
                    .checked_add(u128::from(v.voting_power))
                    .ok_or(ConsensusError::VotingPowerOverflow)?;
            }
        }

        let threshold = model.supermajority_threshold()?;
        if tallied_power < threshold {
            return Err(ConsensusError::InsufficientQuorumPower);
        }

        let payload = bincode::serialize(&(
            self.chain_id.as_str(),
            self.height,
            self.new_round,
            &self.view_change_refs,
        ))
        .map_err(|e| ConsensusError::Serialization(e.to_string()))?;
        let digest = sha256_domain(b"KYRAX_BLS_NEW_VIEW_V1", &payload);

        verifier.verify_fast_aggregate(
            &signer_addrs,
            digest.as_bytes(),
            &self.aggregated_vc_signature,
            DST_BLS_VIEW_CHANGE_V1,
        )
    }
}

/// Production `BlsVerifier` implementation backed by `blst` (`bls-qc` feature).
/// Only public keys that passed Proof-of-Possession (`verify_pop`) may be registered.
#[cfg(feature = "bls-qc")]
#[derive(Clone, Default)]
pub struct RegistryBlsVerifier {
    keys: std::collections::BTreeMap<Address, kyrax_cryptography::bls::BlsPublicKey>,
}

#[cfg(feature = "bls-qc")]
impl RegistryBlsVerifier {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a validator's BLS12-381 public key ONLY after verifying its Proof of Possession.
    pub fn register_with_pop(
        &mut self,
        validator: Address,
        public_key: kyrax_cryptography::bls::BlsPublicKey,
        pop: &kyrax_cryptography::bls::BlsSignature,
    ) -> Result<(), ConsensusError> {
        public_key
            .verify_pop(pop)
            .map_err(|_| ConsensusError::InvalidSignature)?;
        self.keys.insert(validator, public_key);
        Ok(())
    }
}

#[cfg(feature = "bls-qc")]
impl BlsVerifier for RegistryBlsVerifier {
    fn verify_fast_aggregate(
        &self,
        signers: &[Address],
        message: &[u8],
        agg_sig: &AggregatedBlsSignature,
        dst: &[u8],
    ) -> Result<(), ConsensusError> {
        let mut seen = BTreeSet::new();
        let mut pks = Vec::with_capacity(signers.len());
        for addr in signers {
            if !seen.insert(*addr) {
                return Err(ConsensusError::DuplicateVoteInCertificate);
            }
            let pk = self
                .keys
                .get(addr)
                .ok_or(ConsensusError::UnknownValidator)?;
            pks.push(*pk);
        }
        let bls_sig = kyrax_cryptography::bls::BlsSignature(agg_sig.0);
        kyrax_cryptography::bls::verify_fast_aggregate(&pks, message, &bls_sig, dst)
            .map_err(|_| ConsensusError::InvalidSignature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ValidatorInfo;
    use kyrax_cryptography::KeyPair;

    struct AcceptAllTestVerifier;
    impl BlsVerifier for AcceptAllTestVerifier {
        fn verify_fast_aggregate(
            &self,
            signers: &[Address],
            _message: &[u8],
            _agg_sig: &AggregatedBlsSignature,
            _dst: &[u8],
        ) -> Result<(), ConsensusError> {
            if signers.is_empty() {
                return Err(ConsensusError::InsufficientQuorumPower);
            }
            Ok(())
        }
    }

    fn setup_model(n: usize) -> (ChainId, QuorumModel, Vec<Address>) {
        let chain_id = ChainId::new("kyrax-local-devnet-0").unwrap();
        let addrs: Vec<Address> = (0..n)
            .map(|_| KeyPair::generate().public_key().derive_address())
            .collect();
        let model = QuorumModel::new(
            addrs
                .iter()
                .map(|&address| ValidatorInfo {
                    address,
                    voting_power: 100,
                    active: true,
                })
                .collect(),
        )
        .unwrap();
        let sorted_addrs = model.validators().map(|v| v.address).collect();
        (chain_id, model, sorted_addrs)
    }

    #[test]
    fn signer_bitmap_enforces_canonical_trailing_bits() {
        let mut bm = SignerBitmap::empty(10).unwrap();
        bm.set(0).unwrap();
        bm.set(9).unwrap();
        assert_eq!(bm.byte_len(), 2);
        assert_eq!(bm.count_ones(), 2);
        assert!(bm.validate_canonical().is_ok());

        // Set unused trailing bit (bit 10)
        bm.bytes[1] |= 0b0000_0100;
        assert_eq!(
            bm.validate_canonical().unwrap_err(),
            ConsensusError::InvalidQuorumCertificate
        );
    }

    #[test]
    fn aggregated_qc_excludes_known_equivocators() {
        let (chain_id, model, sorted_addrs) = setup_model(4);
        let mut bm = SignerBitmap::empty(4).unwrap();
        bm.set(0).unwrap();
        bm.set(1).unwrap();
        bm.set(2).unwrap();

        let qc = AggregatedQuorumCertificate {
            chain_id: chain_id.clone(),
            height: 1,
            round: 0,
            phase: VotePhase::Prepare,
            block_hash: Hash256::from_bytes([0x42; 32]),
            signers: bm,
            aggregated_signature: AggregatedBlsSignature([0u8; BLS_SIG_MIN_SIG_LEN]),
        };

        let verifier = AcceptAllTestVerifier;
        assert!(qc
            .verify(&chain_id, &model, &BTreeSet::new(), &verifier)
            .is_ok());

        // Excluding 1 of the 3 signers drops power from 300 -> 200 (< 267 threshold)
        let mut excluded = BTreeSet::new();
        excluded.insert(sorted_addrs[0]);
        assert_eq!(
            qc.verify(&chain_id, &model, &excluded, &verifier)
                .unwrap_err(),
            ConsensusError::InsufficientQuorumPower
        );
    }

    #[test]
    fn compact_new_view_rejects_hidden_higher_qc() {
        let (chain_id, model, _) = setup_model(4);
        let mut bm = SignerBitmap::empty(4).unwrap();
        bm.set(0).unwrap();
        bm.set(1).unwrap();
        bm.set(2).unwrap();

        let proposer = model.select_proposer_round_robin(1, 2).unwrap();
        let nv = CompactNewViewMessage {
            chain_id: chain_id.clone(),
            height: 1,
            new_round: 2,
            proposer,
            selected_qc: None,
            view_change_signers: bm,
            view_change_refs: vec![
                CompactViewChangeRef {
                    validator_index: 0,
                    highest_qc_round: Some(1),
                    highest_qc_hash: Some(Hash256::from_bytes([0xaa; 32])),
                },
                CompactViewChangeRef {
                    validator_index: 1,
                    highest_qc_round: None,
                    highest_qc_hash: None,
                },
                CompactViewChangeRef {
                    validator_index: 2,
                    highest_qc_round: None,
                    highest_qc_hash: None,
                },
            ],
            aggregated_vc_signature: AggregatedBlsSignature([0u8; BLS_SIG_MIN_SIG_LEN]),
        };

        let verifier = AcceptAllTestVerifier;
        assert_eq!(
            nv.verify(&chain_id, &model, &BTreeSet::new(), &verifier)
                .unwrap_err(),
            ConsensusError::InvalidNewViewSelection
        );
    }
}
