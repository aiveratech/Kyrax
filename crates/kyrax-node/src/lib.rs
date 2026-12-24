//! # kyrax-node
//!
//! Full node composition root assembling storage, execution, ledger, consensus, networking,
//! and validator boundaries. Phase 5 adds `GenesisConfig` validation enforcing the `n >= 4`
//! minimum BFT topology for local devnet simulations.

use kyrax_consensus::CONSENSUS_MATURITY_STATUS;
use kyrax_types::ChainId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use thiserror::Error;

/// Non-secret node runtime configuration.
/// Private keys must NEVER be stored in this config struct.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeConfig {
    pub node_id: String,
    pub chain_id: ChainId,
    pub p2p_bind: String,
    pub rpc_bind: String,
    pub simulated_mode: bool,
}

impl NodeConfig {
    pub fn local_devnet_default(node_id: impl Into<String>) -> Result<Self, NodeError> {
        Ok(Self {
            node_id: node_id.into(),
            chain_id: ChainId::new("kyrax-local-devnet-0")
                .map_err(|e| NodeError::InvalidConfig(e.to_string()))?,
            p2p_bind: "0.0.0.0:26656".to_string(),
            rpc_bind: "127.0.0.1:26657".to_string(),
            simulated_mode: true,
        })
    }

    pub fn consensus_status(&self) -> &'static str {
        CONSENSUS_MATURITY_STATUS
    }
}

/// Non-secret validator entry in a local devnet genesis file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenesisValidator {
    pub id: String,
    pub address: String,
    pub voting_power: u64,
}

/// Genesis specification validated before starting a local devnet node.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GenesisConfig {
    pub chain_id: String,
    pub target_block_time_ms: u64,
    pub validators: Vec<GenesisValidator>,
}

impl GenesisConfig {
    pub fn validate(&self) -> Result<(), NodeError> {
        ChainId::new(self.chain_id.clone()).map_err(|e| NodeError::InvalidConfig(e.to_string()))?;

        if self.target_block_time_ms < 250 {
            return Err(NodeError::InvalidConfig(
                "target_block_time_ms must be >= 250ms".to_string(),
            ));
        }
        // Require at least 4 validators so f=1 fault tolerance (n >= 3f+1) holds in local devnet
        if self.validators.len() < 4 {
            return Err(NodeError::InvalidGenesis(
                "local devnet requires at least 4 validators (n >= 3f + 1)".to_string(),
            ));
        }

        let mut seen_ids = BTreeSet::new();
        let mut seen_addrs = BTreeSet::new();
        let mut total_power = 0u128;
        for v in &self.validators {
            if v.id.trim().is_empty() || v.voting_power == 0 {
                return Err(NodeError::InvalidGenesis(
                    "validator id must be non-empty and voting_power must be > 0".to_string(),
                ));
            }
            let hex_part = v.address.strip_prefix("kyx1_").ok_or_else(|| {
                NodeError::InvalidGenesis(format!(
                    "invalid validator address prefix: {}",
                    v.address
                ))
            })?;
            if hex_part.len() != 64 || !hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(NodeError::InvalidGenesis(format!(
                    "validator address must be kyx1_ followed by 64 hex chars: {}",
                    v.address
                )));
            }
            total_power = total_power
                .checked_add(u128::from(v.voting_power))
                .ok_or_else(|| NodeError::InvalidGenesis("total voting power overflow".into()))?;
            if !seen_ids.insert(&v.id) {
                return Err(NodeError::InvalidGenesis(format!(
                    "duplicate validator id: {}",
                    v.id
                )));
            }
            if !seen_addrs.insert(&v.address) {
                return Err(NodeError::InvalidGenesis(format!(
                    "duplicate validator address: {}",
                    v.address
                )));
            }
        }
        let _ = total_power;

        Ok(())
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NodeError {
    #[error("invalid node configuration: {0}")]
    InvalidConfig(String),
    #[error("invalid genesis configuration: {0}")]
    InvalidGenesis(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_genesis(count: usize) -> GenesisConfig {
        GenesisConfig {
            chain_id: "kyrax-local-devnet-0".to_string(),
            target_block_time_ms: 2400,
            validators: (0..count)
                .map(|i| GenesisValidator {
                    id: format!("val-{i}"),
                    address: format!("kyx1_{i:064x}"),
                    voting_power: 100,
                })
                .collect(),
        }
    }

    #[test]
    fn default_config_uses_devnet_and_marks_unproven_consensus() {
        let cfg = NodeConfig::local_devnet_default("val-1").unwrap();
        assert_eq!(cfg.chain_id.as_str(), "kyrax-local-devnet-0");
        assert!(cfg.simulated_mode);
        assert_eq!(
            cfg.consensus_status(),
            "RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"
        );
    }

    #[test]
    fn genesis_validation_enforces_four_validators_and_uniqueness() {
        assert!(sample_genesis(3).validate().is_err());
        assert!(sample_genesis(4).validate().is_ok());

        let mut dup = sample_genesis(4);
        dup.validators[1].id = dup.validators[0].id.clone();
        assert!(dup.validate().is_err());
    }
}
