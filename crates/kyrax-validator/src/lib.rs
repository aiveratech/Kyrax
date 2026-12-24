//! # kyrax-validator
//!
//! Validator lifecycle and duty orchestration boundary.
//! Enforces strict isolation of signing keys: keys are never serialized to logs or exposed over RPC.

use kyrax_cryptography::KeyPair;
use kyrax_types::{Address, BlockHeight, Hash256, Round};
use thiserror::Error;

/// Operational status of a local validator instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidatorStatus {
    Inactive,
    ResearchStandby,
    ActiveSimulating,
    HaltedEquivocationGuard,
}

/// High-watermark state preventing accidental double signing after restarts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SigningWatermark {
    pub last_height: BlockHeight,
    pub last_round: Round,
    pub last_signed_hash: Option<Hash256>,
}

impl SigningWatermark {
    pub fn check_and_advance(
        &mut self,
        height: BlockHeight,
        round: Round,
        block_hash: Hash256,
    ) -> Result<(), ValidatorError> {
        if height < self.last_height
            || (height == self.last_height && round < self.last_round)
        {
            return Err(ValidatorError::RollbackAttempt);
        }
        if height == self.last_height && round == self.last_round {
            if let Some(prev) = self.last_signed_hash {
                if prev != block_hash {
                    return Err(ValidatorError::DoubleSignPrevented);
                }
            }
        }
        self.last_height = height;
        self.last_round = round;
        self.last_signed_hash = Some(block_hash);
        Ok(())
    }
}

/// Lightweight local validator shell for Phase 1 foundation.
pub struct ValidatorNode {
    keypair: KeyPair,
    pub status: ValidatorStatus,
    watermark: SigningWatermark,
}

impl ValidatorNode {
    pub fn new_ephemeral() -> Self {
        Self {
            keypair: KeyPair::generate(),
            status: ValidatorStatus::ResearchStandby,
            watermark: SigningWatermark::default(),
        }
    }

    pub fn address(&self) -> Address {
        self.keypair.public_key().derive_address()
    }

    pub fn safe_sign_proposal_digest(
        &mut self,
        height: BlockHeight,
        round: Round,
        block_hash: Hash256,
    ) -> Result<kyrax_cryptography::DigitalSignature, ValidatorError> {
        self.watermark.check_and_advance(height, round, block_hash)?;
        Ok(self.keypair.sign(block_hash.as_bytes()))
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ValidatorError {
    #[error("refusing to sign for a past height or round")]
    RollbackAttempt,
    #[error("double-signing attempt prevented by local high-watermark guard")]
    DoubleSignPrevented,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_watermark_prevents_double_signing() {
        let mut node = ValidatorNode::new_ephemeral();
        let h1 = Hash256::from_bytes([1u8; 32]);
        let h2 = Hash256::from_bytes([2u8; 32]);
        assert!(node.safe_sign_proposal_digest(5, 0, h1).is_ok());
        assert_eq!(
            node.safe_sign_proposal_digest(5, 0, h2).unwrap_err(),
            ValidatorError::DoubleSignPrevented
        );
    }
}
