//! # kyrax-network
//!
//! Transport-agnostic P2P protocol interfaces, peer identity envelopes, and rate limiting policies.
//! Concrete TCP/QUIC transport and Kademlia/peer-discovery implementation are scoped for Phase 5.

use kyrax_types::{BlockHeight, ChainId, Hash256};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Unique peer identifier derived from node transport public key.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PeerId(pub String);

/// Versioned wire message taxonomy.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkMessage {
    Handshake {
        protocol_version: u16,
        chain_id: ChainId,
        best_height: BlockHeight,
    },
    NewTransactionHash(Hash256),
    NewBlockHash {
        height: BlockHeight,
        block_hash: Hash256,
    },
    SyncRequest {
        from_height: BlockHeight,
        max_blocks: u16,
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_max_payload_frame_size() {
        let policy = RateLimitPolicy::default();
        assert!(validate_frame_size(&policy, 1024).is_ok());
        assert!(matches!(
            validate_frame_size(&policy, policy.max_payload_bytes + 1),
            Err(NetworkError::PayloadTooLarge { .. })
        ));
    }
}
