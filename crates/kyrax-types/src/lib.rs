//! # kyrax-types
//!
//! Foundational primitive types shared across the KYRAX workspace.
//! Kept intentionally dependency-light so downstream crates avoid tight coupling.

use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;

/// Length in bytes of a standard KYRAX digest.
pub const HASH_LEN: usize = 32;

/// Length in bytes of a standard KYRAX account/validator address derived from public keys.
pub const ADDRESS_LEN: usize = 32;

/// Fixed 32-byte cryptographic hash wrapper.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
pub struct Hash256(pub [u8; HASH_LEN]);

impl Hash256 {
    pub const ZERO: Self = Self([0u8; HASH_LEN]);

    pub fn from_bytes(bytes: [u8; HASH_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; HASH_LEN] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        hex::encode(self.0)
    }

    pub fn from_hex(s: &str) -> Result<Self, TypeError> {
        let trimmed = s.strip_prefix("0x").unwrap_or(s);
        let decoded = hex::decode(trimmed).map_err(|e| TypeError::InvalidHex(e.to_string()))?;
        if decoded.len() != HASH_LEN {
            return Err(TypeError::InvalidLength {
                expected: HASH_LEN,
                actual: decoded.len(),
            });
        }
        let mut out = [0u8; HASH_LEN];
        out.copy_from_slice(&decoded);
        Ok(Self(out))
    }
}

impl fmt::Debug for Hash256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{}", self.to_hex())
    }
}

impl fmt::Display for Hash256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{}", self.to_hex())
    }
}

/// Fixed 32-byte account or validator identifier.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default)]
pub struct Address(pub [u8; ADDRESS_LEN]);

impl Address {
    pub fn from_bytes(bytes: [u8; ADDRESS_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; ADDRESS_LEN] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        format!("kyx1_{}", hex::encode(self.0))
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_hex())
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_hex())
    }
}

/// Monotonic block height.
pub type BlockHeight = u64;

/// Strictly monotonic per-account sequence number used for replay protection.
pub type Nonce = u64;

/// Consensus round/view counter (research prototype).
pub type Round = u64;

/// Unix timestamp in milliseconds.
pub type TimestampMs = u64;

/// Neutral integer unit placeholder for protocol research.
/// Native coin symbol, decimals, and supply cap remain undecided in Phase 1.
pub type BaseUnit = u128;

/// Chain identifier isolating devnet, testnet, and future networks to prevent cross-chain replay.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct ChainId(String);

impl ChainId {
    pub fn new(value: impl Into<String>) -> Result<Self, TypeError> {
        let s = value.into();
        if s.trim().is_empty() || s.len() > 64 {
            return Err(TypeError::InvalidChainId(s));
        }
        Ok(Self(s))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TypeError {
    #[error("invalid hex encoding: {0}")]
    InvalidHex(String),
    #[error("invalid byte length: expected {expected}, got {actual}")]
    InvalidLength { expected: usize, actual: usize },
    #[error("invalid chain id: '{0}'")]
    InvalidChainId(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_hex_roundtrip() {
        let original = Hash256::from_bytes([0xab; HASH_LEN]);
        let encoded = original.to_string();
        let decoded = Hash256::from_hex(&encoded).expect("valid hex");
        assert_eq!(original, decoded);
    }

    #[test]
    fn hash_hex_rejects_wrong_length() {
        let err = Hash256::from_hex("0xabcd").unwrap_err();
        assert_eq!(
            err,
            TypeError::InvalidLength {
                expected: HASH_LEN,
                actual: 2
            }
        );
    }

    #[test]
    fn chain_id_rejects_empty() {
        assert!(ChainId::new("   ").is_err());
        assert!(ChainId::new("kyrax-local-devnet-0").is_ok());
    }
}
