//! # kyrax-ledger
//!
//! Block commitment (domain-separated binary Merkle root), inclusion proofs,
//! and chain continuity verification.

use kyrax_core::Block;
use kyrax_cryptography::sha256_domain;
use kyrax_types::Hash256;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Supported canonical block header format version.
pub const SUPPORTED_BLOCK_HEADER_VERSION: u16 = 1;

/// One step in a binary Merkle inclusion proof.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MerkleProofStep {
    pub sibling_hash: Hash256,
    /// `true` if `sibling_hash` sits on the left side during parent hashing.
    pub is_left_sibling: bool,
}

/// Complete domain-separated Merkle inclusion proof for a transaction leaf.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MerkleProof {
    pub leaf_index: usize,
    pub leaf_count: usize,
    pub leaf_hash: Hash256,
    pub steps: Vec<MerkleProofStep>,
}

fn finalize_merkle_root(root_node: &Hash256, leaf_count: usize) -> Hash256 {
    let mut payload = [0u8; 40];
    payload[..32].copy_from_slice(root_node.as_bytes());
    payload[32..].copy_from_slice(&(leaf_count as u64).to_le_bytes());
    sha256_domain(b"KYRAX_MERKLE_ROOT_V2", &payload)
}

fn hash_leaf(leaf: &Hash256) -> Hash256 {
    sha256_domain(b"KYRAX_MERKLE_LEAF_V1", leaf.as_bytes())
}

fn hash_node(left: &Hash256, right: &Hash256) -> Hash256 {
    let mut combined = [0u8; 64];
    combined[..32].copy_from_slice(left.as_bytes());
    combined[32..].copy_from_slice(right.as_bytes());
    sha256_domain(b"KYRAX_MERKLE_NODE_V1", &combined)
}

/// Computes a binary Merkle root with leaf/internal node domain separation,
/// non-duplicating odd-node promotion, and leaf-count binding to prevent CVE-2012-2459 attacks.
pub fn compute_merkle_root(leaves: &[Hash256]) -> Hash256 {
    if leaves.is_empty() {
        return sha256_domain(b"KYRAX_MERKLE_EMPTY_V1", &[]);
    }

    let mut level: Vec<Hash256> = leaves.iter().map(hash_leaf).collect();

    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        for pair in level.chunks(2) {
            if pair.len() == 2 {
                next.push(hash_node(&pair[0], &pair[1]));
            } else {
                next.push(pair[0]);
            }
        }
        level = next;
    }

    finalize_merkle_root(&level[0], leaves.len())
}

/// Generates an inclusion proof for `leaf_index` in `leaves`.
pub fn generate_merkle_proof(leaves: &[Hash256], leaf_index: usize) -> Option<MerkleProof> {
    if leaf_index >= leaves.len() {
        return None;
    }
    let mut level: Vec<Hash256> = leaves.iter().map(hash_leaf).collect();
    let mut idx = leaf_index;
    let mut steps = Vec::new();

    while level.len() > 1 {
        let is_right = idx % 2 == 1;
        let sibling_idx = if is_right { idx - 1 } else { idx + 1 };
        if sibling_idx < level.len() {
            steps.push(MerkleProofStep {
                sibling_hash: level[sibling_idx],
                is_left_sibling: is_right,
            });
        }

        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        for pair in level.chunks(2) {
            if pair.len() == 2 {
                next.push(hash_node(&pair[0], &pair[1]));
            } else {
                next.push(pair[0]);
            }
        }
        level = next;
        idx /= 2;
    }

    Some(MerkleProof {
        leaf_index,
        leaf_count: leaves.len(),
        leaf_hash: leaves[leaf_index],
        steps,
    })
}

/// Verifies a Merkle inclusion proof against an expected root hash.
pub fn verify_merkle_proof(proof: &MerkleProof, expected_root: &Hash256) -> bool {
    if proof.leaf_count == 0 || proof.leaf_index >= proof.leaf_count {
        return false;
    }
    let mut current = hash_leaf(&proof.leaf_hash);
    let mut idx = proof.leaf_index;
    let mut level_len = proof.leaf_count;
    let mut steps = proof.steps.iter();

    while level_len > 1 {
        let is_odd_last = level_len % 2 == 1 && idx == level_len - 1;
        if !is_odd_last {
            let Some(step) = steps.next() else {
                return false;
            };
            let expected_left_sibling = idx % 2 == 1;
            if step.is_left_sibling != expected_left_sibling {
                return false;
            }
            current = if step.is_left_sibling {
                hash_node(&step.sibling_hash, &current)
            } else {
                hash_node(&current, &step.sibling_hash)
            };
        }
        idx /= 2;
        level_len = level_len.div_ceil(2);
    }

    if steps.next().is_some() {
        return false;
    }
    finalize_merkle_root(&current, proof.leaf_count) == *expected_root
}

/// Validates structural continuity between a parent block header hash/height and a candidate block.
pub fn validate_block_continuity(
    parent_hash: Hash256,
    parent_height: u64,
    candidate: &Block,
) -> Result<(), LedgerError> {
    if candidate.header.version != SUPPORTED_BLOCK_HEADER_VERSION {
        return Err(LedgerError::UnsupportedVersion {
            expected: SUPPORTED_BLOCK_HEADER_VERSION,
            actual: candidate.header.version,
        });
    }
    if candidate.transactions.len() > kyrax_core::MAX_BLOCK_TXS {
        return Err(LedgerError::TooManyTransactions {
            max: kyrax_core::MAX_BLOCK_TXS,
            actual: candidate.transactions.len(),
        });
    }
    let expected_height = parent_height
        .checked_add(1)
        .ok_or(LedgerError::HeightOverflow)?;
    if candidate.header.height != expected_height {
        return Err(LedgerError::InvalidHeight {
            expected: expected_height,
            actual: candidate.header.height,
        });
    }
    if candidate.header.parent_hash != parent_hash {
        return Err(LedgerError::ParentHashMismatch);
    }

    let tx_hashes: Result<Vec<Hash256>, _> = candidate
        .transactions
        .iter()
        .map(|tx| tx.tx_hash())
        .collect();
    let tx_hashes = tx_hashes.map_err(|e| LedgerError::Core(e.to_string()))?;
    let expected_tx_root = compute_merkle_root(&tx_hashes);

    if candidate.header.transactions_root != expected_tx_root {
        return Err(LedgerError::TransactionsRootMismatch);
    }

    Ok(())
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum LedgerError {
    #[error("block height overflow")]
    HeightOverflow,
    #[error("invalid block height: expected {expected}, got {actual}")]
    InvalidHeight { expected: u64, actual: u64 },
    #[error("candidate block parent hash does not match chain tip")]
    ParentHashMismatch,
    #[error("computed transactions Merkle root does not match header")]
    TransactionsRootMismatch,
    #[error("unsupported block header version: expected {expected}, got {actual}")]
    UnsupportedVersion { expected: u16, actual: u16 },
    #[error("block exceeds max transactions: max {max}, got {actual}")]
    TooManyTransactions { max: usize, actual: usize },
    #[error("core structure error: {0}")]
    Core(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyrax_core::BlockHeader;
    use kyrax_types::{Address, ChainId};

    #[test]
    fn merkle_root_changes_with_leaf_order() {
        let a = Hash256::from_bytes([1u8; 32]);
        let b = Hash256::from_bytes([2u8; 32]);
        assert_ne!(compute_merkle_root(&[a, b]), compute_merkle_root(&[b, a]));
    }

    #[test]
    fn merkle_inclusion_proof_roundtrip_and_tamper_rejection() {
        let leaves: Vec<Hash256> = (1..=5u8).map(|i| Hash256::from_bytes([i; 32])).collect();
        let root = compute_merkle_root(&leaves);

        for i in 0..leaves.len() {
            let proof = generate_merkle_proof(&leaves, i).expect("valid index");
            assert!(verify_merkle_proof(&proof, &root));
        }

        let mut tampered = generate_merkle_proof(&leaves, 2).unwrap();
        tampered.leaf_hash = Hash256::from_bytes([0xff; 32]);
        assert!(!verify_merkle_proof(&tampered, &root));

        let mut wrong_index = generate_merkle_proof(&leaves, 2).unwrap();
        wrong_index.leaf_index = 4;
        assert!(!verify_merkle_proof(&wrong_index, &root));

        let mut single_leaf_bad_idx = generate_merkle_proof(&leaves[..1], 0).unwrap();
        single_leaf_bad_idx.leaf_index = 1;
        assert!(!verify_merkle_proof(
            &single_leaf_bad_idx,
            &compute_merkle_root(&leaves[..1])
        ));
    }

    #[test]
    fn validate_block_continuity_accepts_valid_empty_block() {
        let parent_hash = Hash256::from_bytes([0x11; 32]);
        let tx_root = compute_merkle_root(&[]);
        let block = Block {
            header: BlockHeader {
                version: 1,
                chain_id: ChainId::new("kyrax-local-devnet-0").unwrap(),
                height: 2,
                round: 0,
                timestamp_ms: 1_760_000_001_000,
                parent_hash,
                transactions_root: tx_root,
                state_root: Hash256::ZERO,
                proposer: Address::default(),
            },
            transactions: Vec::new(),
        };
        assert!(validate_block_continuity(parent_hash, 1, &block).is_ok());
    }

    #[test]
    fn validate_block_continuity_rejects_bad_version() {
        let parent_hash = Hash256::from_bytes([0x11; 32]);
        let tx_root = compute_merkle_root(&[]);
        let block = Block {
            header: BlockHeader {
                version: 2,
                chain_id: ChainId::new("kyrax-local-devnet-0").unwrap(),
                height: 2,
                round: 0,
                timestamp_ms: 1_760_000_001_000,
                parent_hash,
                transactions_root: tx_root,
                state_root: Hash256::ZERO,
                proposer: Address::default(),
            },
            transactions: Vec::new(),
        };
        assert_eq!(
            validate_block_continuity(parent_hash, 1, &block),
            Err(LedgerError::UnsupportedVersion {
                expected: SUPPORTED_BLOCK_HEADER_VERSION,
                actual: 2,
            })
        );
    }

    #[test]
    fn merkle_root_rejects_odd_leaf_duplication_ambiguity() {
        let a = Hash256::from_bytes([1u8; 32]);
        let b = Hash256::from_bytes([2u8; 32]);
        let c = Hash256::from_bytes([3u8; 32]);
        let root_three = compute_merkle_root(&[a, b, c]);
        let root_dup = compute_merkle_root(&[a, b, c, c]);
        assert_ne!(root_three, root_dup);
        let proof_c = generate_merkle_proof(&[a, b, c], 2).unwrap();
        assert!(verify_merkle_proof(&proof_c, &root_three));
        assert!(!verify_merkle_proof(&proof_c, &root_dup));
    }
}
