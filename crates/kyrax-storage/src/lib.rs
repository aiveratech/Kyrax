//! # kyrax-storage
//!
//! Pluggable storage abstraction separating ledger/state logic from physical disk engines.
//! Phase 3 adds typed namespace metadata keys (`LATEST_HEIGHT_KEY`, `LATEST_STATE_ROOT_KEY`)
//! while keeping persistent engine selection (RocksDB vs redb) decoupled.

use std::collections::BTreeMap;
use thiserror::Error;

pub const LATEST_HEIGHT_KEY: &[u8] = b"meta:latest_height";
pub const LATEST_STATE_ROOT_KEY: &[u8] = b"meta:latest_state_root";

/// Logical namespace separating block, transaction index, state, and metadata keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StorageNamespace {
    Blocks,
    BlockIndex,
    Transactions,
    AccountState,
    ValidatorState,
    Metadata,
}

/// Atomic batch write operations.
#[derive(Clone, Debug)]
pub enum BatchOp {
    Put {
        namespace: StorageNamespace,
        key: Vec<u8>,
        value: Vec<u8>,
    },
    Delete {
        namespace: StorageNamespace,
        key: Vec<u8>,
    },
}

/// Trait implemented by persistent KV engines (e.g. RocksDB/redb benchmarked in Phase 3) and test doubles.
pub trait StorageBackend: Send + Sync {
    fn get(&self, ns: StorageNamespace, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError>;
    fn apply_batch(&mut self, ops: Vec<BatchOp>) -> Result<(), StorageError>;

    fn put_block_meta(
        &mut self,
        height: u64,
        state_root: [u8; 32],
    ) -> Result<(), StorageError> {
        self.apply_batch(vec![
            BatchOp::Put {
                namespace: StorageNamespace::Metadata,
                key: LATEST_HEIGHT_KEY.to_vec(),
                value: height.to_le_bytes().to_vec(),
            },
            BatchOp::Put {
                namespace: StorageNamespace::Metadata,
                key: LATEST_STATE_ROOT_KEY.to_vec(),
                value: state_root.to_vec(),
            },
        ])
    }

    fn get_latest_height(&self) -> Result<Option<u64>, StorageError> {
        match self.get(StorageNamespace::Metadata, LATEST_HEIGHT_KEY)? {
            Some(bytes) => {
                let arr: [u8; 8] = bytes.try_into().map_err(|_| StorageError::Corruption)?;
                Ok(Some(u64::from_le_bytes(arr)))
            }
            None => Ok(None),
        }
    }
}

/// Deterministic in-memory storage backend for unit tests and consensus simulations.
#[derive(Default)]
pub struct InMemoryStorage {
    entries: BTreeMap<(StorageNamespace, Vec<u8>), Vec<u8>>,
}

impl StorageBackend for InMemoryStorage {
    fn get(&self, ns: StorageNamespace, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
        Ok(self.entries.get(&(ns, key.to_vec())).cloned())
    }

    fn apply_batch(&mut self, ops: Vec<BatchOp>) -> Result<(), StorageError> {
        for op in ops {
            match op {
                BatchOp::Put {
                    namespace,
                    key,
                    value,
                } => {
                    self.entries.insert((namespace, key), value);
                }
                BatchOp::Delete { namespace, key } => {
                    self.entries.remove(&(namespace, key));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("storage I/O error: {0}")]
    Io(String),
    #[error("corrupted record in storage namespace")]
    Corruption,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_put_and_delete_isolate_namespaces() {
        let mut store = InMemoryStorage::default();
        store
            .apply_batch(vec![
                BatchOp::Put {
                    namespace: StorageNamespace::Blocks,
                    key: b"k1".to_vec(),
                    value: b"block-val".to_vec(),
                },
                BatchOp::Put {
                    namespace: StorageNamespace::AccountState,
                    key: b"k1".to_vec(),
                    value: b"state-val".to_vec(),
                },
            ])
            .unwrap();

        assert_eq!(
            store.get(StorageNamespace::Blocks, b"k1").unwrap(),
            Some(b"block-val".to_vec())
        );
        assert_eq!(
            store.get(StorageNamespace::AccountState, b"k1").unwrap(),
            Some(b"state-val".to_vec())
        );

        store
            .apply_batch(vec![BatchOp::Delete {
                namespace: StorageNamespace::Blocks,
                key: b"k1".to_vec(),
            }])
            .unwrap();
        assert_eq!(store.get(StorageNamespace::Blocks, b"k1").unwrap(), None);
        assert!(store
            .get(StorageNamespace::AccountState, b"k1")
            .unwrap()
            .is_some());
    }

    #[test]
    fn block_meta_roundtrip_stores_height_and_root() {
        let mut store = InMemoryStorage::default();
        store.put_block_meta(42, [0x9a; 32]).unwrap();
        assert_eq!(store.get_latest_height().unwrap(), Some(42));
        assert_eq!(
            store
                .get(StorageNamespace::Metadata, LATEST_STATE_ROOT_KEY)
                .unwrap(),
            Some(vec![0x9a; 32])
        );
    }
}
