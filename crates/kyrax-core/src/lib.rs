//! # kyrax-core
//!
//! Canonical block, block header, and transaction structures.
//! All hashing uses deterministic binary encoding (`bincode`) paired with domain-separated SHA-256.

use kyrax_cryptography::{sha256_domain, DigitalSignature, PublicKey};
use kyrax_types::{Address, BaseUnit, BlockHeight, ChainId, Hash256, Nonce, Round, TimestampMs};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Maximum permitted transaction memo size in bytes.
pub const MAX_TX_MEMO_BYTES: usize = 1024;
/// Maximum permitted transactions per block.
pub const MAX_BLOCK_TXS: usize = 10_000;

/// Unsigned transaction payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransactionPayload {
    pub chain_id: ChainId,
    pub sender: Address,
    pub recipient: Address,
    /// Neutral base unit placeholder; native coin economics are not finalized in Phase 1.
    pub amount: BaseUnit,
    pub fee_unit: BaseUnit,
    pub nonce: Nonce,
    pub memo: Vec<u8>,
}

impl TransactionPayload {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, CoreError> {
        bincode::serialize(self).map_err(|e| CoreError::Serialization(e.to_string()))
    }

    pub fn signing_digest(&self) -> Result<Hash256, CoreError> {
        Ok(sha256_domain(b"KYRAX_TX_SIGN_V1", &self.canonical_bytes()?))
    }
}

/// Signed transaction carrying sender public key and detached signature.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedTransaction {
    pub payload: TransactionPayload,
    pub sender_public_key: PublicKey,
    pub signature: DigitalSignature,
}

impl SignedTransaction {
    pub fn tx_hash(&self) -> Result<Hash256, CoreError> {
        let bytes =
            bincode::serialize(self).map_err(|e| CoreError::Serialization(e.to_string()))?;
        Ok(sha256_domain(b"KYRAX_TX_ID_V1", &bytes))
    }

    pub fn verify_signature_and_sender(&self) -> Result<(), CoreError> {
        if self.payload.memo.len() > MAX_TX_MEMO_BYTES {
            return Err(CoreError::MemoTooLarge);
        }
        let derived = self.sender_public_key.derive_address();
        if derived != self.payload.sender {
            return Err(CoreError::SenderAddressMismatch);
        }
        let digest = self.payload.signing_digest()?;
        self.sender_public_key
            .verify(digest.as_bytes(), &self.signature)
            .map_err(|_| CoreError::InvalidSignature)
    }
}

/// Immutable block header committing to parent, transactions, and deterministic state root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockHeader {
    pub version: u16,
    pub chain_id: ChainId,
    pub height: BlockHeight,
    pub round: Round,
    pub timestamp_ms: TimestampMs,
    pub parent_hash: Hash256,
    pub transactions_root: Hash256,
    pub state_root: Hash256,
    pub proposer: Address,
}

impl BlockHeader {
    pub fn hash(&self) -> Result<Hash256, CoreError> {
        let bytes =
            bincode::serialize(self).map_err(|e| CoreError::Serialization(e.to_string()))?;
        Ok(sha256_domain(b"KYRAX_BLOCK_HEADER_V1", &bytes))
    }
}

/// Complete block pairing header and ordered transaction list.
#[derive(Clone, Serialize, Deserialize)]
pub struct Block {
    pub header: BlockHeader,
    pub transactions: Vec<SignedTransaction>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CoreError {
    #[error("serialization failure: {0}")]
    Serialization(String),
    #[error("sender address does not match public key derivation")]
    SenderAddressMismatch,
    #[error("transaction signature verification failed")]
    InvalidSignature,
    #[error("transaction memo exceeds maximum allowed size")]
    MemoTooLarge,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kyrax_cryptography::KeyPair;

    #[test]
    fn signed_transaction_verifies_valid_sender() {
        let kp = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();
        let payload = TransactionPayload {
            chain_id: ChainId::new("kyrax-local-devnet-0").unwrap(),
            sender: kp.public_key().derive_address(),
            recipient,
            amount: 100,
            fee_unit: 1,
            nonce: 0,
            memo: b"devnet-test".to_vec(),
        };
        let digest = payload.signing_digest().unwrap();
        let signed = SignedTransaction {
            payload,
            sender_public_key: kp.public_key(),
            signature: kp.sign(digest.as_bytes()),
        };
        assert!(signed.verify_signature_and_sender().is_ok());
        assert_ne!(signed.tx_hash().unwrap(), Hash256::ZERO);
    }

    #[test]
    fn block_header_hash_is_deterministic() {
        let header = BlockHeader {
            version: 1,
            chain_id: ChainId::new("kyrax-local-devnet-0").unwrap(),
            height: 1,
            round: 0,
            timestamp_ms: 1_760_000_000_000,
            parent_hash: Hash256::ZERO,
            transactions_root: Hash256::ZERO,
            state_root: Hash256::ZERO,
            proposer: Address::default(),
        };
        let first = header.hash().unwrap();
        let second = header.hash().unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn oversized_memo_is_rejected() {
        let kp = KeyPair::generate();
        let recipient = KeyPair::generate().public_key().derive_address();
        let payload = TransactionPayload {
            chain_id: ChainId::new("kyrax-local-devnet-0").unwrap(),
            sender: kp.public_key().derive_address(),
            recipient,
            amount: 1,
            fee_unit: 1,
            nonce: 0,
            memo: vec![0xaa; MAX_TX_MEMO_BYTES + 1],
        };
        let digest = payload.signing_digest().unwrap();
        let signed = SignedTransaction {
            payload,
            sender_public_key: kp.public_key(),
            signature: kp.sign(digest.as_bytes()),
        };
        assert_eq!(
            signed.verify_signature_and_sender(),
            Err(CoreError::MemoTooLarge)
        );
    }
}
