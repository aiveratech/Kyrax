//! # kyrax-network
//!
//! P2P protocol interfaces, consensus message envelopes, peer rate limiting, bounded
//! out-of-order consensus message buffering, and concrete TCP + Noise XX
//! (`Noise_XX_25519_ChaChaPoly_SHA256`) encrypted transport (`transport` module).
//!
//! NOTE: Kademlia peer discovery, NAT traversal, and live multi-host WAN testing remain open.

pub mod transport;

pub use transport::{
    decode_frame_header, derive_peer_id, dial_noise_tcp, generate_noise_static_keypair,
    NoiseTcpConnection, NoiseTcpListener, NoiseTcpReader, NoiseTcpWriter, ReplayCache,
    TransportConfig, NOISE_PATTERN, PROTOCOL_VERSION,
};

use kyrax_consensus::{
    QuorumCertificate, QuorumModel, SignedConsensusVote, SignedNewView, SignedProposal,
    SignedViewChange,
};
use kyrax_types::{BlockHeight, ChainId, Hash256, Round};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use thiserror::Error;

/// Unique peer identifier derived from node transport public key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PeerId(pub String);

/// Versioned wire message taxonomy.
///
/// Compatibility strategy: payloads use non-self-describing `bincode` fixint encoding.
/// Incompatible layout changes MUST bump `PROTOCOL_VERSION` (currently `3`) so nodes fail
/// closed during the post-Noise `Handshake` with `NetworkError::ProtocolVersionMismatch`.
/// Devnet upgrades across protocol versions require a coordinated restart; rolling mixed-version
/// upgrades are unsupported until a self-describing envelope format is adopted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkMessage {
    Handshake {
        protocol_version: u16,
        chain_id: ChainId,
        best_height: BlockHeight,
    },
    PeerAnnounce {
        listen_addr: String,
        peer_id: PeerId,
    },
    PeerList(Vec<String>),
    NewTransactionHash(Hash256),
    /// Bounded canonical bincode-encoded `SignedTransaction` payload (protocol v3).
    TransactionPayload(Vec<u8>),
    /// Bounded canonical bincode-encoded `Block` envelope for height/hash (protocol v3).
    BlockBody {
        height: BlockHeight,
        block_hash: Hash256,
        encoded_block: Vec<u8>,
    },
    NewBlockHash {
        height: BlockHeight,
        block_hash: Hash256,
    },
    BlockProposal {
        proposal: SignedProposal,
        prev_block_hash: Hash256,
        header_round: Round,
        header_proposer: kyrax_types::Address,
    },
    ConsensusVote(SignedConsensusVote),
    ViewChange(SignedViewChange),
    NewView(SignedNewView),
    QuorumCertificate(QuorumCertificate),
    SyncRequest {
        from_height: BlockHeight,
        max_blocks: u16,
    },
    SyncResponse {
        height: BlockHeight,
        prev_block_hash: Hash256,
        round: Round,
        header_round: Round,
        proposer: kyrax_types::Address,
        block_hash: Hash256,
        commit_qc: QuorumCertificate,
    },
    Ping(u64),
    Pong(u64),
}

/// DoS protection / rate-limit configuration per peer.
#[derive(Clone, Debug)]
pub struct RateLimitPolicy {
    pub max_messages_per_sec: u32,
    pub max_payload_bytes: usize,
    pub max_inbound_peers: usize,
}

impl Default for RateLimitPolicy {
    fn default() -> Self {
        Self {
            max_messages_per_sec: 120,
            max_payload_bytes: 2 * 1024 * 1024, // 2 MiB hard frame cap
            max_inbound_peers: 64,
        }
    }
}

/// Validates incoming frame constraints before deserializing potentially untrusted bytes.
pub fn validate_frame_size(policy: &RateLimitPolicy, byte_len: usize) -> Result<(), NetworkError> {
    if byte_len > policy.max_payload_bytes {
        return Err(NetworkError::PayloadTooLarge {
            max_bytes: policy.max_payload_bytes,
            actual_bytes: byte_len,
        });
    }
    Ok(())
}

/// Deterministic per-peer tumbling-window rate limiter enforcing `max_messages_per_sec`
/// and `max_inbound_peers` bounds.
pub struct PeerRateLimiter {
    policy: RateLimitPolicy,
    windows: BTreeMap<PeerId, (u64, u32)>, // (window_sec, count)
}

impl PeerRateLimiter {
    pub fn new(policy: RateLimitPolicy) -> Self {
        Self {
            policy,
            windows: BTreeMap::new(),
        }
    }

    pub fn tracked_peer_count(&self) -> usize {
        self.windows.len()
    }

    /// Checks inbound peer cap and per-second message quota at Unix second `now_sec`.
    pub fn check_message(&mut self, peer: &PeerId, now_sec: u64) -> Result<(), NetworkError> {
        if !self.windows.contains_key(peer) && self.windows.len() >= self.policy.max_inbound_peers {
            return Err(NetworkError::MaxPeersExceeded);
        }
        let entry = self.windows.entry(peer.clone()).or_insert((now_sec, 0));
        if entry.0 != now_sec {
            *entry = (now_sec, 0);
        }
        if entry.1 >= self.policy.max_messages_per_sec {
            return Err(NetworkError::RateLimited);
        }
        entry.1 += 1;
        Ok(())
    }

    /// Removes inactive peer entries whose window is strictly older than `cutoff_sec`.
    pub fn prune_older_than(&mut self, cutoff_sec: u64) {
        self.windows.retain(|_, (sec, _)| *sec >= cutoff_sec);
    }
}

/// Memory-bounded buffer holding early/out-of-order `SignedConsensusVote` messages for future
/// `(height, round)` slots so brief network jitter does not silently drop valid votes.
pub struct FutureMessageBuffer {
    max_height_ahead: u64,
    max_round_ahead: u64,
    max_total_messages: usize,
    max_per_slot: usize,
    slots: BTreeMap<(BlockHeight, Round), VecDeque<SignedConsensusVote>>,
    total_count: usize,
}

impl FutureMessageBuffer {
    pub fn new(
        max_height_ahead: u64,
        max_round_ahead: u64,
        max_total_messages: usize,
        max_per_slot: usize,
    ) -> Self {
        Self {
            max_height_ahead,
            max_round_ahead,
            max_total_messages,
            max_per_slot,
            slots: BTreeMap::new(),
            total_count: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.total_count
    }

    pub fn is_empty(&self) -> bool {
        self.total_count == 0
    }

    /// Cryptographically verifies `vote` (`chain_id`, Ed25519 signature, derived address, and
    /// active membership in `model`) BEFORE checking horizon/capacity and buffering.
    /// Exact duplicates in the same slot are ignored idempotently.
    pub fn push(
        &mut self,
        expected_chain_id: &ChainId,
        model: &QuorumModel,
        current_height: BlockHeight,
        current_round: Round,
        vote: SignedConsensusVote,
    ) -> Result<(), NetworkError> {
        let target_h = vote.vote.height;
        let target_r = vote.vote.round;
        if target_h < current_height || (target_h == current_height && target_r <= current_round) {
            return Err(NetworkError::StaleMessage);
        }
        if target_h.saturating_sub(current_height) > self.max_height_ahead
            || (target_h == current_height
                && target_r.saturating_sub(current_round) > self.max_round_ahead)
        {
            return Err(NetworkError::MessageTooFarAhead);
        }
        if self.total_count >= self.max_total_messages {
            return Err(NetworkError::BufferFull);
        }

        // Mandatory cryptographic verification before trusting or storing any untrusted vote
        vote.verify(expected_chain_id)
            .map_err(|_| NetworkError::InvalidConsensusMessage)?;
        if model.active_power_of(&vote.vote.voter) == 0 {
            return Err(NetworkError::UnauthorizedValidator);
        }
        let slot = self.slots.entry((target_h, target_r)).or_default();
        if slot.iter().any(|existing| existing == &vote) {
            return Ok(());
        }
        if slot.iter().any(|existing| {
            existing.vote.voter == vote.vote.voter
                && existing.vote.phase == vote.vote.phase
                && existing.vote.block_hash != vote.vote.block_hash
        }) {
            return Err(NetworkError::EquivocationDetected);
        }
        if slot.len() >= self.max_per_slot {
            return Err(NetworkError::BufferFull);
        }
        slot.push_back(vote);
        self.total_count += 1;
        Ok(())
    }

    /// Removes and returns all buffered votes targeting `(height, round)`.
    pub fn drain_ready(&mut self, height: BlockHeight, round: Round) -> Vec<SignedConsensusVote> {
        if let Some(queue) = self.slots.remove(&(height, round)) {
            let drained: Vec<SignedConsensusVote> = queue.into_iter().collect();
            self.total_count = self.total_count.saturating_sub(drained.len());
            drained
        } else {
            Vec::new()
        }
    }

    /// Drops buffered messages older than `(min_height, min_round)` once finalized/advanced.
    pub fn prune_below(&mut self, min_height: BlockHeight, min_round: Round) {
        let stale_keys: Vec<(BlockHeight, Round)> = self
            .slots
            .keys()
            .copied()
            .filter(|(h, r)| *h < min_height || (*h == min_height && *r < min_round))
            .collect();
        for key in stale_keys {
            if let Some(removed) = self.slots.remove(&key) {
                self.total_count = self.total_count.saturating_sub(removed.len());
            }
        }
    }
}

/// Abstract P2P transport boundary.
pub trait PeerNetwork: Send + Sync {
    fn broadcast(&self, message: NetworkMessage) -> Result<(), NetworkError>;
    fn connected_peer_count(&self) -> usize;
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NetworkError {
    #[error("incoming frame exceeds limit ({actual_bytes} > {max_bytes} bytes)")]
    PayloadTooLarge {
        max_bytes: usize,
        actual_bytes: usize,
    },
    #[error("peer rejected: chain id mismatch")]
    ChainIdMismatch,
    #[error("peer exceeded rate limit")]
    RateLimited,
    #[error("maximum inbound peer limit reached")]
    MaxPeersExceeded,
    #[error("message is older than or equal to current consensus slot")]
    StaleMessage,
    #[error("message exceeds allowed future height/round horizon")]
    MessageTooFarAhead,
    #[error("future message buffer capacity reached")]
    BufferFull,
    #[error("consensus vote failed signature or chain_id verification before buffering")]
    InvalidConsensusMessage,
    #[error("consensus vote sender is not an active validator")]
    UnauthorizedValidator,
    #[error("transport I/O error: {0}")]
    Io(String),
    #[error("Noise protocol error: {0}")]
    Noise(String),
    #[error("network operation timed out")]
    Timeout,
    #[error("peer rejected: protocol version mismatch")]
    ProtocolVersionMismatch,
    #[error("duplicate replayed frame rejected")]
    ReplayDetected,
    #[error("peer connection closed")]
    ConnectionClosed,
    #[error("frame serialization or framing error: {0}")]
    Serialization(String),
    #[error("peer authentication failed")]
    PeerAuthFailed,
    #[error("conflicting vote (equivocation) rejected before buffering")]
    EquivocationDetected,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyrax_consensus::{ConsensusVote, ValidatorInfo, VotePhase};
    use kyrax_cryptography::KeyPair;

    fn test_chain_id() -> ChainId {
        ChainId::new("kyrax-local-devnet-0").unwrap()
    }

    fn make_model_and_keys(count: usize) -> (QuorumModel, Vec<KeyPair>) {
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
        (model, keys)
    }

    fn sign_vote(
        chain_id: &ChainId,
        kp: &KeyPair,
        height: BlockHeight,
        round: Round,
        hash_byte: u8,
    ) -> SignedConsensusVote {
        SignedConsensusVote::sign_with(
            ConsensusVote {
                chain_id: chain_id.clone(),
                height,
                round,
                phase: VotePhase::Prepare,
                block_hash: Hash256::from_bytes([hash_byte; 32]),
                voter: kp.public_key().derive_address(),
            },
            kp,
        )
        .unwrap()
    }

    #[test]
    fn enforces_max_payload_frame_size() {
        let policy = RateLimitPolicy::default();
        assert!(validate_frame_size(&policy, 1024).is_ok());
        assert!(matches!(
            validate_frame_size(&policy, policy.max_payload_bytes + 1),
            Err(NetworkError::PayloadTooLarge { .. })
        ));
    }

    #[test]
    fn rate_limiter_enforces_per_second_quota_and_peer_cap() {
        let mut limiter = PeerRateLimiter::new(RateLimitPolicy {
            max_messages_per_sec: 2,
            max_payload_bytes: 1024,
            max_inbound_peers: 2,
        });
        let p1 = PeerId("peer-1".into());
        let p2 = PeerId("peer-2".into());
        let p3 = PeerId("peer-3".into());

        assert!(limiter.check_message(&p1, 100).is_ok());
        assert!(limiter.check_message(&p1, 100).is_ok());
        assert_eq!(
            limiter.check_message(&p1, 100),
            Err(NetworkError::RateLimited)
        );
        // Next second resets quota and allows new messages
        assert!(limiter.check_message(&p1, 101).is_ok());
        assert!(limiter.check_message(&p2, 101).is_ok());
        assert_eq!(
            limiter.check_message(&p3, 101),
            Err(NetworkError::MaxPeersExceeded)
        );
        // Pruning stale windows keeps active ones intact and frees space once expired
        limiter.prune_older_than(101);
        assert_eq!(limiter.tracked_peer_count(), 2);
        limiter.prune_older_than(102);
        assert_eq!(limiter.tracked_peer_count(), 0);
        assert!(limiter.check_message(&p3, 102).is_ok());
    }

    #[test]
    fn future_buffer_verifies_before_insert_bounds_capacity_and_drains_ready() {
        let chain_id = test_chain_id();
        let other_chain = ChainId::new("kyrax-other-net").unwrap();
        let (model, keys) = make_model_and_keys(4);
        let outsider = KeyPair::generate();
        let mut buf = FutureMessageBuffer::new(2, 3, 2, 2);

        // 1. Forged signature MUST be rejected before entering buffer
        let mut forged = sign_vote(&chain_id, &keys[0], 10, 1, 0x11);
        forged.vote.block_hash = Hash256::from_bytes([0x99; 32]);
        assert_eq!(
            buf.push(&chain_id, &model, 10, 0, forged),
            Err(NetworkError::InvalidConsensusMessage)
        );

        // 2. Wrong chain_id MUST be rejected before entering buffer
        let wrong_chain = sign_vote(&other_chain, &keys[0], 10, 1, 0x11);
        assert_eq!(
            buf.push(&chain_id, &model, 10, 0, wrong_chain),
            Err(NetworkError::InvalidConsensusMessage)
        );

        // 3. Unauthorized non-validator MUST be rejected before entering buffer
        let unauth = sign_vote(&chain_id, &outsider, 10, 1, 0x11);
        assert_eq!(
            buf.push(&chain_id, &model, 10, 0, unauth),
            Err(NetworkError::UnauthorizedValidator)
        );
        assert!(buf.is_empty());

        // 4. Valid future vote accepted; exact duplicate ignored idempotently; conflicting vote rejected
        let v_r1_a = sign_vote(&chain_id, &keys[0], 10, 1, 0x11);
        assert!(buf.push(&chain_id, &model, 10, 0, v_r1_a.clone()).is_ok());
        assert!(buf.push(&chain_id, &model, 10, 0, v_r1_a.clone()).is_ok());
        let v_r1_conflict = sign_vote(&chain_id, &keys[0], 10, 1, 0x44);
        assert_eq!(
            buf.push(&chain_id, &model, 10, 0, v_r1_conflict),
            Err(NetworkError::EquivocationDetected)
        );
        assert_eq!(buf.len(), 1);

        // 5. Stale & too-far-ahead rejected
        assert_eq!(
            buf.push(
                &chain_id,
                &model,
                10,
                0,
                sign_vote(&chain_id, &keys[1], 10, 0, 0x22)
            ),
            Err(NetworkError::StaleMessage)
        );
        assert_eq!(
            buf.push(
                &chain_id,
                &model,
                10,
                0,
                sign_vote(&chain_id, &keys[1], 10, 9, 0x33)
            ),
            Err(NetworkError::MessageTooFarAhead)
        );

        // 6. Capacity cap enforced (max_total_messages = 2)
        let v_r1_b = sign_vote(&chain_id, &keys[1], 10, 1, 0x11);
        let v_r2_c = sign_vote(&chain_id, &keys[2], 10, 2, 0x11);
        assert!(buf.push(&chain_id, &model, 10, 0, v_r1_b.clone()).is_ok());
        assert_eq!(
            buf.push(&chain_id, &model, 10, 0, v_r2_c),
            Err(NetworkError::BufferFull)
        );

        // 7. Drain returns ready votes and clears slot
        let drained = buf.drain_ready(10, 1);
        assert_eq!(drained, vec![v_r1_a, v_r1_b]);
        assert!(buf.is_empty());

        // 8. Prune drops stale future slots cleanly
        assert!(buf
            .push(
                &chain_id,
                &model,
                10,
                0,
                sign_vote(&chain_id, &keys[0], 10, 2, 0x44)
            )
            .is_ok());
        buf.prune_below(10, 3);
        assert!(buf.is_empty());
    }

    #[test]
    fn malformed_sync_response_deserialization_fails_closed() {
        use bincode::Options;
        let chain_id = test_chain_id();
        let kp = KeyPair::generate();
        let proposer = kp.public_key().derive_address();
        let block_hash = Hash256::from_bytes([0x55; 32]);
        let vote = SignedConsensusVote::sign_with(
            ConsensusVote {
                chain_id: chain_id.clone(),
                height: 1,
                round: 1,
                phase: VotePhase::Commit,
                block_hash,
                voter: proposer,
            },
            &kp,
        )
        .unwrap();
        let msg = NetworkMessage::SyncResponse {
            height: 1,
            prev_block_hash: Hash256::ZERO,
            round: 1,
            header_round: 0,
            proposer,
            block_hash,
            commit_qc: QuorumCertificate {
                chain_id,
                height: 1,
                round: 1,
                phase: VotePhase::Commit,
                block_hash,
                votes: vec![vote],
            },
        };
        let encoded = bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .with_limit(2 * 1024 * 1024)
            .serialize(&msg)
            .unwrap();
        assert!(encoded.len() > 16);
        let truncated = &encoded[..encoded.len() - 5];
        assert!(bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .with_limit(2 * 1024 * 1024)
            .deserialize::<NetworkMessage>(truncated)
            .is_err());

        let mut garbage = vec![0u8; 32];
        garbage[0] = 11; // SyncResponse variant tag with truncated invalid body
        assert!(bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .with_limit(2 * 1024 * 1024)
            .deserialize::<NetworkMessage>(&garbage)
            .is_err());

        // Round-trip matches exact origin header vs commit round
        let decoded: NetworkMessage = bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .with_limit(2 * 1024 * 1024)
            .deserialize(&encoded)
            .unwrap();
        assert_eq!(decoded, msg);
    }
}
