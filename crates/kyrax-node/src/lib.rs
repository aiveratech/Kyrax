//! # kyrax-node
//!
//! Full node composition root assembling storage, execution, ledger, consensus, networking,
//! metrics, and validator key management boundaries. Enforces fail-closed startup guards:
//! - `KYRAX_NETWORK` only permits `local-devnet` or `simulated-devnet` while consensus remains
//!   `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE` (`mainnet` / `live` / `public-testnet` refused).
//! - `PersistentDevnet` requires a `FileKeyManager` (`key_file`) or explicit `KeyPair`.
//! - `ProductionValidator` refuses startup without an external `HsmProvider` AND refuses
//!   production operation while consensus remains unproven.

pub mod daemon;
pub mod metrics;

pub use metrics::NodeMetrics;

use kyrax_consensus::{QuorumModel, ValidatorInfo, CONSENSUS_MATURITY_STATUS};
use kyrax_cryptography::{sha256_domain, KeyPair};
use kyrax_storage::AtomicFileStorage;
use kyrax_types::{Address, BlockHeight, ChainId, Hash256};
use kyrax_validator::{
    EphemeralKeyManager, ExternalHsmKeyManager, FileKeyManager, HsmProvider, KeyManager,
    ValidatorNode,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const DEFAULT_NODE_STORE_FILE: &str = "node_state.stg";
pub const DEFAULT_VALIDATOR_KEY_FILE: &str = "validator.key";
pub const DEFAULT_NETWORK_PROFILE: &str = "local-devnet";
pub const DEFAULT_CHAIN_ID: &str = "kyrax-local-devnet-0";
pub const DEFAULT_P2P_BIND: &str = "127.0.0.1:26656";
pub const DEFAULT_RPC_BIND: &str = "127.0.0.1:26657";
pub const DEFAULT_LOG_LEVEL: &str = "info";

/// Non-secret node runtime configuration.
/// Private keys must NEVER be stored in this config struct.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NodeConfig {
    pub node_id: String,
    pub network: String,
    pub chain_id: ChainId,
    pub p2p_bind: String,
    #[serde(default)]
    pub p2p_advertise_addr: Option<String>,
    pub rpc_bind: String,
    pub log_level: String,
    pub bootstrap_peers: Vec<String>,
    pub metrics_bind: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub key_file: Option<PathBuf>,
    pub genesis_file: Option<PathBuf>,
    pub max_height: Option<BlockHeight>,
    pub block_interval_ms: u64,
    pub round_timeout_ms: u64,
    pub validator_mode: ValidatorRunMode,
    pub simulated_mode: bool,
}

/// Validates a `host:port` or `SocketAddr` peer address and rejects wildcard IPs (`0.0.0.0`, `::`).
pub fn is_valid_peer_addr(addr: &str) -> bool {
    let trimmed = addr.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control() || b == b'/' || b == b'\\')
    {
        return false;
    }
    if let Ok(sock) = trimmed.parse::<SocketAddr>() {
        return !sock.ip().is_unspecified() && sock.port() > 0;
    }
    let Some((host, port_str)) = trimmed.rsplit_once(':') else {
        return false;
    };
    if host.is_empty() || host.len() > 253 || host == "0.0.0.0" || host == "::" || host == "[::]" {
        return false;
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return false;
    }
    matches!(port_str.parse::<u16>(), Ok(p) if p > 0)
}

/// Explicit validator operating mode preventing accidental ephemeral production usage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValidatorRunMode {
    DevEphemeral,
    PersistentDevnet,
    ProductionValidator,
}

impl NodeConfig {
    pub fn local_devnet_default(node_id: impl Into<String>) -> Result<Self, NodeError> {
        Ok(Self {
            node_id: node_id.into(),
            network: DEFAULT_NETWORK_PROFILE.to_string(),
            chain_id: ChainId::new(DEFAULT_CHAIN_ID)
                .map_err(|e| NodeError::InvalidConfig(e.to_string()))?,
            p2p_bind: DEFAULT_P2P_BIND.to_string(),
            p2p_advertise_addr: None,
            rpc_bind: DEFAULT_RPC_BIND.to_string(),
            log_level: DEFAULT_LOG_LEVEL.to_string(),
            bootstrap_peers: Vec::new(),
            metrics_bind: None,
            data_dir: Some(PathBuf::from("./kyrax-devnet-data")),
            key_file: None,
            genesis_file: None,
            max_height: None,
            block_interval_ms: 250,
            round_timeout_ms: 3_000,
            validator_mode: ValidatorRunMode::DevEphemeral,
            simulated_mode: true,
        })
    }

    /// Validates `KYRAX_NETWORK`, `KYRAX_CHAIN_ID`, `KYRAX_P2P_BIND`, `KYRAX_RPC_BIND`,
    /// `KYRAX_LOG_LEVEL`, and `KYRAX_BOOTSTRAP_PEERS` (fail-closed on live/mainnet or bad values).
    pub fn apply_env_overrides(
        &mut self,
        network: Option<&str>,
        chain_id: Option<&str>,
        p2p_bind: Option<&str>,
        rpc_bind: Option<&str>,
        log_level: Option<&str>,
        bootstrap_peers: Option<&str>,
    ) -> Result<(), NodeError> {
        if let Some(net) = network {
            let trimmed = net.trim().to_ascii_lowercase();
            match trimmed.as_str() {
                "local-devnet" | "simulated-devnet" => {
                    self.network = trimmed;
                }
                "mainnet" | "live" | "public-testnet" => {
                    return Err(NodeError::ConsensusNotProductionReady);
                }
                other => {
                    return Err(NodeError::InvalidConfig(format!(
                        "unsupported KYRAX_NETWORK='{other}'; allowed: local-devnet, simulated-devnet"
                    )));
                }
            }
        }

        if let Some(cid) = chain_id {
            self.chain_id = ChainId::new(cid.trim())
                .map_err(|e| NodeError::InvalidConfig(format!("invalid KYRAX_CHAIN_ID: {e}")))?;
        }

        if let Some(p2p) = p2p_bind {
            let trimmed = p2p.trim();
            trimmed.parse::<SocketAddr>().map_err(|e| {
                NodeError::InvalidConfig(format!("invalid KYRAX_P2P_BIND='{trimmed}': {e}"))
            })?;
            self.p2p_bind = trimmed.to_string();
        }

        if let Some(rpc) = rpc_bind {
            let trimmed = rpc.trim();
            trimmed.parse::<SocketAddr>().map_err(|e| {
                NodeError::InvalidConfig(format!("invalid KYRAX_RPC_BIND='{trimmed}': {e}"))
            })?;
            self.rpc_bind = trimmed.to_string();
        }

        if let Some(level) = log_level {
            let trimmed = level.trim().to_ascii_lowercase();
            match trimmed.as_str() {
                "trace" | "debug" | "info" | "warn" | "error" => {
                    self.log_level = trimmed;
                }
                other => {
                    return Err(NodeError::InvalidConfig(format!(
                        "invalid KYRAX_LOG_LEVEL='{other}'; expected trace|debug|info|warn|error"
                    )));
                }
            }
        }

        if let Some(peers) = bootstrap_peers {
            let parsed: Vec<String> = peers
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .collect();
            for peer in &parsed {
                if !is_valid_peer_addr(peer) {
                    return Err(NodeError::InvalidConfig(format!(
                        "invalid KYRAX_BOOTSTRAP_PEERS entry='{peer}'; expected dialable host:port"
                    )));
                }
            }
            self.bootstrap_peers = parsed;
        }

        Ok(())
    }

    pub fn consensus_status(&self) -> &'static str {
        CONSENSUS_MATURITY_STATUS
    }
}

/// Bootstraps durable `AtomicFileStorage` and restores `SigningWatermark` into `ValidatorNode`.
/// Delegates to `bootstrap_node_with_hsm` with no external HSM provider.
pub fn bootstrap_node(
    config: &NodeConfig,
    persistent_key: Option<KeyPair>,
) -> Result<(AtomicFileStorage, ValidatorNode), NodeError> {
    bootstrap_node_with_hsm(config, persistent_key, None)
}

/// Bootstraps durable storage and validator key management with explicit fail-closed guards.
pub fn bootstrap_node_with_hsm(
    config: &NodeConfig,
    persistent_key: Option<KeyPair>,
    hsm_provider: Option<Box<dyn HsmProvider>>,
) -> Result<(AtomicFileStorage, ValidatorNode), NodeError> {
    bootstrap_node_with_genesis_identity(config, persistent_key, hsm_provider, None, false)
}

/// Bootstraps storage only after enforcing the configured genesis identity.
/// The daemon uses this entry point so the genesis pin is checked before validator
/// construction can restore persisted signing watermark state.
pub(crate) fn bootstrap_node_with_genesis_identity(
    config: &NodeConfig,
    persistent_key: Option<KeyPair>,
    hsm_provider: Option<Box<dyn HsmProvider>>,
    genesis_hash: Option<&str>,
    enforce_genesis_identity: bool,
) -> Result<(AtomicFileStorage, ValidatorNode), NodeError> {
    if config.validator_mode == ValidatorRunMode::ProductionValidator || !config.simulated_mode {
        if hsm_provider.is_none() {
            return Err(NodeError::MissingHsmProvider);
        }
        // Validate external HSM configuration before refusing unproven consensus
        let _hsm = ExternalHsmKeyManager::connect(hsm_provider.expect("checked is_none above"))
            .map_err(|e| NodeError::ValidatorInitError(e.to_string()))?;
        return Err(NodeError::ConsensusNotProductionReady);
    }

    let data_dir = config.data_dir.as_ref().ok_or(NodeError::MissingDataDir)?;
    let store_path = data_dir.join(DEFAULT_NODE_STORE_FILE);
    let mut store =
        AtomicFileStorage::open(&store_path).map_err(|e| NodeError::StorageError(e.to_string()))?;
    if enforce_genesis_identity {
        crate::daemon::ensure_genesis_identity(&mut store, genesis_hash)?;
    }

    let key_manager: Box<dyn KeyManager> = match config.validator_mode {
        ValidatorRunMode::PersistentDevnet => {
            if let Some(key_path) = &config.key_file {
                let km = FileKeyManager::load_or_create(key_path)
                    .map_err(|e| NodeError::ValidatorInitError(e.to_string()))?;
                Box::new(km)
            } else if let Some(kp) = persistent_key {
                Box::new(EphemeralKeyManager::from_keypair(kp))
            } else {
                return Err(NodeError::MissingPersistentKeyManager);
            }
        }
        ValidatorRunMode::DevEphemeral => {
            let kp = persistent_key.unwrap_or_else(KeyPair::generate);
            Box::new(EphemeralKeyManager::from_keypair(kp))
        }
        ValidatorRunMode::ProductionValidator => {
            return Err(NodeError::ConsensusNotProductionReady);
        }
    };

    let validator =
        ValidatorNode::from_key_manager_and_store(config.chain_id.clone(), key_manager, &store)
            .map_err(|e| NodeError::ValidatorInitError(e.to_string()))?;

    Ok((store, validator))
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
            let normalized_addr = format!("kyx1_{}", hex_part.to_ascii_lowercase());
            if !seen_addrs.insert(normalized_addr) {
                return Err(NodeError::InvalidGenesis(format!(
                    "duplicate validator address: {}",
                    v.address
                )));
            }
        }
        let _ = total_power;

        Ok(())
    }

    pub fn load_from_file(path: &Path) -> Result<Self, NodeError> {
        let raw = fs::read_to_string(path).map_err(|e| {
            NodeError::InvalidGenesis(format!(
                "failed to read genesis file '{}': {e}",
                path.display()
            ))
        })?;
        let parsed: Self = serde_json::from_str(&raw).map_err(|e| {
            NodeError::InvalidGenesis(format!(
                "failed to parse genesis JSON '{}': {e}",
                path.display()
            ))
        })?;
        parsed.validate()?;
        Ok(parsed)
    }

    pub fn to_quorum_model(&self) -> Result<QuorumModel, NodeError> {
        self.validate()?;
        let mut infos = Vec::with_capacity(self.validators.len());
        for v in &self.validators {
            let hex_part = v
                .address
                .strip_prefix("kyx1_")
                .ok_or_else(|| NodeError::InvalidGenesis("missing kyx1_ prefix".into()))?;
            let parsed = Hash256::from_hex(hex_part)
                .map_err(|e| NodeError::InvalidGenesis(format!("invalid validator hex: {e}")))?;
            infos.push(ValidatorInfo {
                address: Address::from_bytes(*parsed.as_bytes()),
                voting_power: v.voting_power,
                active: true,
            });
        }
        QuorumModel::new(infos).map_err(|e| NodeError::InvalidGenesis(e.to_string()))
    }

    /// Computes a canonical genesis hash independent of validator ordering and hex casing.
    pub fn canonical_genesis_hash(&self) -> Result<String, NodeError> {
        self.validate()?;
        let mut normalized = self.clone();
        for v in &mut normalized.validators {
            let hex_part = v.address.strip_prefix("kyx1_").unwrap_or(&v.address);
            v.address = format!("kyx1_{}", hex_part.to_ascii_lowercase());
        }
        normalized
            .validators
            .sort_by(|a, b| a.address.cmp(&b.address).then_with(|| a.id.cmp(&b.id)));
        let bytes = bincode::serialize(&normalized)
            .map_err(|e| NodeError::InvalidGenesis(e.to_string()))?;
        Ok(sha256_domain(b"KYRAX_GENESIS_V1", &bytes).to_string())
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NodeError {
    #[error("invalid node configuration: {0}")]
    InvalidConfig(String),
    #[error("invalid genesis configuration: {0}")]
    InvalidGenesis(String),
    #[error("persistent data_dir must be configured")]
    MissingDataDir,
    #[error("persistent devnet mode requires a key_file path or external key manager")]
    MissingPersistentKeyManager,
    #[error("production validator mode requires an external HSM/KMS key provider")]
    MissingHsmProvider,
    #[error(
        "refusing production validator mode: consensus is RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"
    )]
    ConsensusNotProductionReady,
    #[error("storage initialization or corruption error: {0}")]
    StorageError(String),
    #[error("validator initialization or watermark recovery failed: {0}")]
    ValidatorInitError(String),
    #[error("network/daemon runtime error: {0}")]
    RuntimeError(String),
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
    fn genesis_identity_is_checked_before_validator_state_restore() {
        use kyrax_storage::{
            AtomicFileStorage, BatchOp, StorageBackend, StorageNamespace, GENESIS_IDENTITY_KEY,
        };
        use std::time::{SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let data_dir = std::env::temp_dir().join(format!(
            "kyrax_genesis_preflight_{}_{}",
            std::process::id(),
            nonce
        ));
        fs::create_dir_all(&data_dir).unwrap();

        let store_path = data_dir.join(DEFAULT_NODE_STORE_FILE);
        let mut store = AtomicFileStorage::open(&store_path).unwrap();
        store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::Metadata,
                key: GENESIS_IDENTITY_KEY.to_vec(),
                value: b"pinned-genesis".to_vec(),
            }])
            .unwrap();
        drop(store);

        let mut config = NodeConfig::local_devnet_default("val-preflight").unwrap();
        config.data_dir = Some(data_dir.clone());
        config.validator_mode = ValidatorRunMode::PersistentDevnet;
        config.key_file = None;

        let result = bootstrap_node_with_genesis_identity(
            &config,
            None,
            None,
            Some("different-genesis"),
            true,
        );
        assert!(matches!(result, Err(NodeError::InvalidGenesis(_))));

        fs::remove_dir_all(&data_dir).unwrap();
    }

    #[test]
    fn default_config_uses_devnet_and_marks_unproven_consensus() {
        let cfg = NodeConfig::local_devnet_default("val-1").unwrap();
        assert_eq!(cfg.network, "local-devnet");
        assert_eq!(cfg.chain_id.as_str(), "kyrax-local-devnet-0");
        assert_eq!(cfg.p2p_bind, "127.0.0.1:26656");
        assert_eq!(cfg.rpc_bind, "127.0.0.1:26657");
        assert_eq!(cfg.log_level, "info");
        assert!(cfg.simulated_mode);
        assert_eq!(
            cfg.consensus_status(),
            "RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE"
        );
    }

    #[test]
    fn env_overrides_validate_formats_and_refuse_mainnet() {
        let mut cfg = NodeConfig::local_devnet_default("val-1").unwrap();
        cfg.apply_env_overrides(
            Some("local-devnet"),
            Some("kyrax-devnet-test-1"),
            Some("127.0.0.1:27656"),
            Some("127.0.0.1:27657"),
            Some("debug"),
            Some("127.0.0.1:26656, kyrax-validator-2:26656"),
        )
        .unwrap();
        assert_eq!(cfg.chain_id.as_str(), "kyrax-devnet-test-1");
        assert_eq!(cfg.p2p_bind, "127.0.0.1:27656");
        assert_eq!(cfg.rpc_bind, "127.0.0.1:27657");
        assert_eq!(cfg.log_level, "debug");
        assert_eq!(cfg.bootstrap_peers.len(), 2);

        assert_eq!(
            cfg.apply_env_overrides(Some("mainnet"), None, None, None, None, None),
            Err(NodeError::ConsensusNotProductionReady)
        );
        assert!(cfg
            .apply_env_overrides(None, None, Some("not-a-socket"), None, None, None)
            .is_err());
        assert!(cfg
            .apply_env_overrides(None, None, None, Some("99999"), None, None)
            .is_err());
        assert!(cfg
            .apply_env_overrides(None, None, None, None, Some("verbose"), None)
            .is_err());
        assert!(cfg
            .apply_env_overrides(None, None, None, None, None, Some("missing-port"))
            .is_err());
    }

    #[test]
    fn genesis_validation_enforces_four_validators_and_uniqueness() {
        assert!(sample_genesis(3).validate().is_err());
        assert!(sample_genesis(4).validate().is_ok());

        let mut dup = sample_genesis(4);
        dup.validators[1].id = dup.validators[0].id.clone();
        assert!(dup.validate().is_err());
    }

    #[test]
    fn peer_addr_validation_rejects_wildcard_and_malformed_entries() {
        assert!(is_valid_peer_addr("127.0.0.1:26656"));
        assert!(is_valid_peer_addr("kyrax-node-1:26656"));
        assert!(is_valid_peer_addr("[::1]:26656"));

        assert!(!is_valid_peer_addr("0.0.0.0:26656"));
        assert!(!is_valid_peer_addr("[::]:26656"));
        assert!(!is_valid_peer_addr("127.0.0.1:0"));
        assert!(!is_valid_peer_addr("bad/path:26656"));
        assert!(!is_valid_peer_addr(""));
    }

    #[test]
    fn canonical_genesis_hash_ignores_order_and_hex_case() {
        let g1 = sample_genesis(4);
        let mut g2 = g1.clone();
        g2.validators.reverse();
        for v in &mut g2.validators {
            let hex_part = v.address.strip_prefix("kyx1_").unwrap();
            v.address = format!("kyx1_{}", hex_part.to_ascii_uppercase());
        }

        assert_eq!(
            g1.canonical_genesis_hash().unwrap(),
            g2.canonical_genesis_hash().unwrap()
        );

        let mut dup_case = g1;
        let hex_part = dup_case.validators[0]
            .address
            .strip_prefix("kyx1_")
            .unwrap()
            .to_ascii_uppercase();
        dup_case.validators[1].address = format!("kyx1_{hex_part}");
        assert!(dup_case.validate().is_err());
    }
}
