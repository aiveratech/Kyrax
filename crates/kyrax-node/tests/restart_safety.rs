//! Integration tests verifying `AUD-003` node startup persistence, `FileKeyManager`
//! permissions/backup/corruption, `HsmProvider` fail-closed production guards, and
//! same-key crash/restart double-signing prevention.

use kyrax_consensus::VotePhase;
use kyrax_cryptography::{DigitalSignature, KeyPair, PublicKey};
use kyrax_node::{
    bootstrap_node, bootstrap_node_with_hsm, NodeConfig, NodeError, ValidatorRunMode,
    DEFAULT_NODE_STORE_FILE,
};
use kyrax_storage::{BatchOp, StorageBackend, StorageError, StorageNamespace};
use kyrax_types::Hash256;
use kyrax_validator::{
    FileKeyManager, HsmConfig, HsmProvider, KeyBackendKind, SigningWatermark, ValidatorError,
    ValidatorNode,
};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

struct FailingDisk;
impl StorageBackend for FailingDisk {
    fn get(&self, _ns: StorageNamespace, _key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(None)
    }

    fn apply_batch(&mut self, _ops: Vec<BatchOp>) -> Result<(), StorageError> {
        Err(StorageError::Io("injected write error".into()))
    }
}

struct StubHsm {
    config: HsmConfig,
    kp: KeyPair,
}

impl HsmProvider for StubHsm {
    fn config(&self) -> &HsmConfig {
        &self.config
    }

    fn public_key(&self) -> Result<PublicKey, ValidatorError> {
        Ok(self.kp.public_key())
    }

    fn sign_digest(&self, digest: &[u8]) -> Result<DigitalSignature, ValidatorError> {
        Ok(self.kp.sign(digest))
    }
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("kyrax_node_{label}_{nanos}"))
}

#[test]
fn refuses_production_validator_mode_without_hsm_and_while_consensus_unproven() {
    let dir = temp_dir("prod_refuse");

    let mut prod = NodeConfig::local_devnet_default("val-prod").unwrap();
    prod.data_dir = Some(dir.clone());
    prod.validator_mode = ValidatorRunMode::ProductionValidator;
    prod.simulated_mode = false;

    // Without external HSM/KMS provider -> MissingHsmProvider
    assert_eq!(
        bootstrap_node(&prod, None).err(),
        Some(NodeError::MissingHsmProvider)
    );
    // Even with raw in-memory keypair -> still MissingHsmProvider
    assert_eq!(
        bootstrap_node(&prod, Some(KeyPair::from_seed_bytes([0x42u8; 32]))).err(),
        Some(NodeError::MissingHsmProvider)
    );

    // Even WITH a configured external HSM provider -> MUST fail closed while consensus is unproven
    let hsm = StubHsm {
        config: HsmConfig {
            provider_name: "stub-kms".into(),
            endpoint: "kms://local".into(),
            key_id: "val-prod-1".into(),
        },
        kp: KeyPair::from_seed_bytes([0x42u8; 32]),
    };
    assert_eq!(
        bootstrap_node_with_hsm(&prod, None, Some(Box::new(hsm))).err(),
        Some(NodeError::ConsensusNotProductionReady)
    );

    let mut dev_persist_no_key = NodeConfig::local_devnet_default("val-persist").unwrap();
    dev_persist_no_key.data_dir = Some(dir.clone());
    dev_persist_no_key.validator_mode = ValidatorRunMode::PersistentDevnet;
    assert_eq!(
        bootstrap_node(&dev_persist_no_key, None).err(),
        Some(NodeError::MissingPersistentKeyManager)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn persistent_devnet_file_key_manager_restart_backup_and_corruption_checks() {
    let dir = temp_dir("file_km_restart");
    let key_path = dir.join("validator.key");
    let backup_path = dir.join("validator.key.bak");
    let h1 = Hash256::from_bytes([0x11; 32]);
    let h2 = Hash256::from_bytes([0x22; 32]);

    let mut config = NodeConfig::local_devnet_default("val-1").unwrap();
    config.data_dir = Some(dir.clone());
    config.key_file = Some(key_path.clone());
    config.validator_mode = ValidatorRunMode::PersistentDevnet;

    // Session 1: auto-create 0o600 FileKeyManager, sign Prepare(10, 0, h1)
    let first_addr = {
        let (mut store, mut node) = bootstrap_node(&config, None).unwrap();
        assert_eq!(node.key_backend_kind(), KeyBackendKind::DevnetFile);
        let addr = node.address();
        let signed = node
            .safe_sign_vote_persistent(&mut store, 10, 0, VotePhase::Prepare, h1)
            .unwrap();
        assert!(signed.verify(&config.chain_id).is_ok());
        addr
    };

    // Backup key file while valid
    let loaded_km = FileKeyManager::load(&key_path).unwrap();
    loaded_km.backup_to(&backup_path).unwrap();

    // Session 2: restart loads exact same FileKeyManager & watermark
    {
        let (mut store, mut node) = bootstrap_node(&config, None).unwrap();
        assert_eq!(node.address(), first_addr);
        assert_eq!(node.watermark().last_height, 10);
        assert_eq!(node.watermark().last_round, 0);
        assert_eq!(node.watermark().last_phase, Some(VotePhase::Prepare));

        assert_eq!(
            node.safe_sign_vote_persistent(&mut store, 10, 0, VotePhase::PreCommit, h2)
                .err(),
            Some(ValidatorError::DoubleSignPrevented)
        );
        assert_eq!(
            node.safe_sign_vote_persistent(&mut store, 9, 0, VotePhase::Prepare, h1)
                .err(),
            Some(ValidatorError::RollbackAttempt)
        );
        assert!(node
            .safe_sign_vote_persistent(&mut store, 10, 0, VotePhase::PreCommit, h1)
            .is_ok());
        assert_eq!(
            node.safe_sign_vote_persistent(&mut store, 10, 0, VotePhase::Prepare, h1)
                .err(),
            Some(ValidatorError::PhaseRollbackAttempt)
        );
    }

    // Corrupt key file -> restart MUST fail closed
    let mut raw_key = fs::read(&key_path).unwrap();
    let k_idx = raw_key.len() - 1;
    raw_key[k_idx] ^= 0xff;
    fs::write(&key_path, raw_key).unwrap();
    assert!(matches!(
        bootstrap_node(&config, None),
        Err(NodeError::ValidatorInitError(_))
    ));

    // Restore from backup -> succeeds again with exact same address
    fs::copy(&backup_path, &key_path).unwrap();
    {
        let (_store, restored) = bootstrap_node(&config, None).unwrap();
        assert_eq!(restored.address(), first_addr);
    }

    // Corrupt persisted store file -> restart MUST fail closed
    let store_path = dir.join(DEFAULT_NODE_STORE_FILE);
    let mut raw = fs::read(&store_path).unwrap();
    let idx = raw.len() - 1;
    raw[idx] ^= 0xff;
    fs::write(&store_path, raw).unwrap();
    assert!(matches!(
        bootstrap_node(&config, None),
        Err(NodeError::StorageError(_))
    ));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn disk_write_failure_aborts_before_signing_or_advancing_watermark() {
    let config = NodeConfig::local_devnet_default("val-fail").unwrap();
    let mut node = ValidatorNode::from_keypair_and_store(
        config.chain_id,
        KeyPair::from_seed_bytes([0x33u8; 32]),
        &FailingDisk,
    )
    .unwrap();
    let mut disk = FailingDisk;

    let res = node.safe_sign_vote_persistent(
        &mut disk,
        15,
        2,
        VotePhase::Prepare,
        Hash256::from_bytes([0xaa; 32]),
    );
    assert!(matches!(res, Err(ValidatorError::PersistenceError(_))));
    assert_eq!(node.watermark(), SigningWatermark::default());
}
