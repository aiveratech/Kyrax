//! # kyrax-storage
//!
//! Pluggable storage abstraction separating ledger/state logic from physical disk engines.
//! Phase 3 adds typed namespace metadata keys (`LATEST_HEIGHT_KEY`, `LATEST_STATE_ROOT_KEY`).
//! Phase C security remediation adds `VALIDATOR_WATERMARK_KEY`, `CONSENSUS_HEIGHT_STATE_KEY`,
//! and `AtomicFileStorage` (fsync + atomic rename + SHA-256 checksum, fail-closed on corruption)
//! for local devnet and crash-recovery testing.
//!
//! NOTE: High-throughput embedded engines (RocksDB vs redb) remain planned for later phases.

use bincode::Options;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
#[cfg(any(not(unix), test))]
use std::fs::{self, File, OpenOptions};
use std::io::Read;
#[cfg(not(unix))]
use std::io::Write;
use std::path::Path;
#[cfg(any(not(unix), test))]
use std::path::PathBuf;
#[cfg(not(unix))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(unix)]
mod secure_fs;
#[cfg(unix)]
use secure_fs::SecureSnapshotPath;
use thiserror::Error;

#[cfg(all(unix, test))]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

pub const LATEST_HEIGHT_KEY: &[u8] = b"meta:latest_height";
pub const LATEST_STATE_ROOT_KEY: &[u8] = b"meta:latest_state_root";
pub const VALIDATOR_WATERMARK_KEY: &[u8] = b"validator:signing_watermark";
pub const CONSENSUS_HEIGHT_STATE_KEY: &[u8] = b"consensus:height_state";
pub const CONSENSUS_HEADER_META_KEY: &[u8] = b"consensus:header_meta";

const FILE_MAGIC: &[u8; 8] = b"KYXSTG01";
const CHECKSUM_LEN: usize = 32;
const MAX_STORAGE_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;
#[cfg(not(unix))]
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Logical namespace separating block, transaction index, state, and metadata keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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

/// Trait implemented by persistent KV engines and deterministic test doubles.
pub trait StorageBackend: Send + Sync {
    fn get(&self, ns: StorageNamespace, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError>;
    fn apply_batch(&mut self, ops: Vec<BatchOp>) -> Result<(), StorageError>;

    fn put_block_meta(&mut self, height: u64, state_root: [u8; 32]) -> Result<(), StorageError> {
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

type SnapshotEntries = BTreeMap<(StorageNamespace, Vec<u8>), Vec<u8>>;

fn decode_snapshot_entries(payload: &[u8], limit: u64) -> Result<SnapshotEntries, StorageError> {
    if payload.len() as u64 > limit {
        return Err(StorageError::Corruption);
    }
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(limit)
        .deserialize(payload)
        .map_err(|_| StorageError::Corruption)
}

/// Crash-safe, fail-closed single-file KV store for local devnet watermark and consensus
/// state recovery. Commits use write-to-temp, `sync_all()`, atomic rename, and SHA-256 verification.
pub struct AtomicFileStorage {
    #[cfg(not(unix))]
    path: PathBuf,
    entries: SnapshotEntries,
    // A storage handle inherited through fork must not be used by the child process.
    owner_pid: u32,
    #[cfg(unix)]
    secure_path: SecureSnapshotPath,
}

#[cfg(any(not(unix), test))]
fn create_temp_snapshot_file(path: &Path) -> Result<File, StorageError> {
    let mut opts = OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let file = opts
        .open(path)
        .map_err(|e| StorageError::Io(e.to_string()))?;
    #[cfg(unix)]
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .map_err(|e| StorageError::Io(e.to_string()))?;
    Ok(file)
}

impl AtomicFileStorage {
    fn ensure_process_owner(&self) -> Result<(), StorageError> {
        if self.owner_pid != std::process::id() {
            return Err(StorageError::Io(
                "storage handle cannot be used after fork; reopen it in the child process"
                    .to_string(),
            ));
        }
        Ok(())
    }

    /// Opens an existing snapshot file (failing closed on corruption) or creates an empty store.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let path = path.as_ref().to_path_buf();
        #[cfg(unix)]
        let (file, secure_path) = {
            let secure = SecureSnapshotPath::open(&path)
                .map_err(|error| StorageError::Io(error.to_string()))?;
            let file = secure
                .open_snapshot()
                .map_err(|error| StorageError::Io(error.to_string()))?;
            (file, secure)
        };

        #[cfg(not(unix))]
        let file = {
            let mut read_options = OpenOptions::new();
            read_options.read(true);
            match read_options.open(&path) {
                Ok(file) => {
                    if !file
                        .metadata()
                        .map_err(|e| StorageError::Io(e.to_string()))?
                        .file_type()
                        .is_file()
                    {
                        return Err(StorageError::Io(
                            "snapshot path is not a regular file".to_string(),
                        ));
                    }
                    Some(file)
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(StorageError::Io(error.to_string())),
            }
        };

        let Some(file) = file else {
            return Ok(Self {
                #[cfg(not(unix))]
                path,
                entries: BTreeMap::new(),
                owner_pid: std::process::id(),
                #[cfg(unix)]
                secure_path,
            });
        };

        let header_len = FILE_MAGIC.len() + CHECKSUM_LEN;
        let max_file_bytes = MAX_STORAGE_SNAPSHOT_BYTES + header_len as u64;
        let mut raw = Vec::new();
        file.take(max_file_bytes + 1)
            .read_to_end(&mut raw)
            .map_err(|e| StorageError::Io(e.to_string()))?;

        if raw.len() as u64 > max_file_bytes
            || raw.len() < header_len
            || &raw[..FILE_MAGIC.len()] != FILE_MAGIC
        {
            return Err(StorageError::Corruption);
        }

        let stored_checksum = &raw[FILE_MAGIC.len()..header_len];
        let payload = &raw[header_len..];
        let computed = Sha256::digest(payload);
        if computed.as_slice() != stored_checksum {
            return Err(StorageError::Corruption);
        }

        let entries = decode_snapshot_entries(payload, MAX_STORAGE_SNAPSHOT_BYTES)?;

        Ok(Self {
            #[cfg(not(unix))]
            path,
            entries,
            owner_pid: std::process::id(),
            #[cfg(unix)]
            secure_path,
        })
    }

    fn flush_atomic(&self, snapshot: &SnapshotEntries) -> Result<(), StorageError> {
        let payload = bincode::serialize(snapshot).map_err(|e| StorageError::Io(e.to_string()))?;
        let checksum = Sha256::digest(&payload);

        let mut snapshot_bytes =
            Vec::with_capacity(FILE_MAGIC.len() + CHECKSUM_LEN + payload.len());
        snapshot_bytes.extend_from_slice(FILE_MAGIC);
        snapshot_bytes.extend_from_slice(&checksum);
        snapshot_bytes.extend_from_slice(&payload);

        #[cfg(unix)]
        {
            self.secure_path
                .replace_snapshot(&snapshot_bytes)
                .map_err(|error| StorageError::Io(error.to_string()))?;
            Ok(())
        }

        #[cfg(not(unix))]
        {
            let parent = self
                .path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            fs::create_dir_all(parent).map_err(|e| StorageError::Io(e.to_string()))?;

            let nonce = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
            let tmp_name = format!(
                ".{}.tmp.{}.{}",
                self.path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("kyrax_store"),
                std::process::id(),
                nonce
            );
            let tmp_path = parent.join(tmp_name);
            let mut file = create_temp_snapshot_file(&tmp_path)?;
            file.write_all(&snapshot_bytes)
                .map_err(|e| StorageError::Io(e.to_string()))?;
            file.sync_all()
                .map_err(|e| StorageError::Io(e.to_string()))?;
            drop(file);
            fs::rename(&tmp_path, &self.path).map_err(|e| StorageError::Io(e.to_string()))?;
            let dir = File::open(parent).map_err(|e| StorageError::Io(e.to_string()))?;
            dir.sync_all()
                .map_err(|e| StorageError::Io(e.to_string()))?;
            Ok(())
        }
    }
}

impl StorageBackend for AtomicFileStorage {
    fn get(&self, ns: StorageNamespace, key: &[u8]) -> Result<Option<Vec<u8>>, StorageError> {
        self.ensure_process_owner()?;
        Ok(self.entries.get(&(ns, key.to_vec())).cloned())
    }

    fn apply_batch(&mut self, ops: Vec<BatchOp>) -> Result<(), StorageError> {
        self.ensure_process_owner()?;
        // Apply to a staged clone so failed disk flush never corrupts in-memory state
        let mut staged = self.entries.clone();
        for op in ops {
            match op {
                BatchOp::Put {
                    namespace,
                    key,
                    value,
                } => {
                    staged.insert((namespace, key), value);
                }
                BatchOp::Delete { namespace, key } => {
                    staged.remove(&(namespace, key));
                }
            }
        }
        self.flush_atomic(&staged)?;
        self.entries = staged;
        Ok(())
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum StorageError {
    #[error("storage I/O error: {0}")]
    Io(String),
    #[error("corrupted record in storage namespace")]
    Corruption,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("kyrax_{label}_{nanos}.stg"))
    }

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

    #[test]
    fn atomic_file_storage_rejects_inherited_process_owner() {
        let path = unique_temp_path("fork_owner_guard");
        let mut store = AtomicFileStorage::open(&path).unwrap();
        store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::Metadata,
                key: b"before".to_vec(),
                value: b"committed".to_vec(),
            }])
            .unwrap();
        let before = fs::read(&path).unwrap();

        // Simulate the PID mismatch that a forked child observes on the inherited handle.
        store.owner_pid = std::process::id().wrapping_add(1);
        assert!(matches!(
            store.get(StorageNamespace::Metadata, b"before"),
            Err(StorageError::Io(message)) if message.contains("after fork")
        ));
        assert!(matches!(
            store.apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::Metadata,
                key: b"after".to_vec(),
                value: b"must-not-commit".to_vec(),
            }]),
            Err(StorageError::Io(message)) if message.contains("after fork")
        ));
        assert_eq!(fs::read(&path).unwrap(), before);

        drop(store);
        let _ = fs::remove_file(&path);
        #[cfg(unix)]
        let _ = fs::remove_file(path.parent().unwrap().join(format!(
            ".{}.lock",
            path.file_name().unwrap().to_string_lossy()
        )));
    }

    #[test]
    fn atomic_file_storage_persists_across_reopen_and_fails_closed_on_corruption() {
        let path = unique_temp_path("atomic_roundtrip");
        {
            let mut store = AtomicFileStorage::open(&path).unwrap();
            store
                .apply_batch(vec![BatchOp::Put {
                    namespace: StorageNamespace::ValidatorState,
                    key: VALIDATOR_WATERMARK_KEY.to_vec(),
                    value: b"wm-v1".to_vec(),
                }])
                .unwrap();
        }
        {
            let reopened = AtomicFileStorage::open(&path).unwrap();
            assert_eq!(
                reopened
                    .get(StorageNamespace::ValidatorState, VALIDATOR_WATERMARK_KEY)
                    .unwrap(),
                Some(b"wm-v1".to_vec())
            );
        }

        // Flip one byte to simulate corruption; open MUST fail closed
        let mut bytes = fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        fs::write(&path, bytes).unwrap();
        assert_eq!(
            AtomicFileStorage::open(&path).err(),
            Some(StorageError::Corruption)
        );

        let _ = fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_file_storage_rejects_fifo_snapshot_without_blocking() {
        use std::os::unix::ffi::OsStrExt;

        let path = unique_temp_path("snapshot_fifo");
        let path_c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: path_c is a valid NUL-terminated path and mkfifo does not retain it.
        let result = unsafe { libc::mkfifo(path_c.as_ptr(), 0o600) };
        assert_eq!(
            result,
            0,
            "mkfifo failed: {}",
            std::io::Error::last_os_error()
        );

        assert!(matches!(
            AtomicFileStorage::open(&path),
            Err(StorageError::Io(message)) if message == "snapshot path is not a regular file"
        ));

        fs::remove_file(&path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_file_storage_rejects_snapshot_symlinks() {
        use std::os::unix::fs::symlink;

        let path = unique_temp_path("snapshot_symlink");
        let target = unique_temp_path("snapshot_symlink_target");
        fs::write(&target, b"do-not-follow").unwrap();
        symlink(&target, &path).unwrap();

        assert!(matches!(
            AtomicFileStorage::open(&path),
            Err(StorageError::Io(_))
        ));
        assert_eq!(fs::read(&target).unwrap(), b"do-not-follow");

        fs::remove_file(&path).unwrap();
        fs::remove_file(&target).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn atomic_file_storage_does_not_truncate_temp_symlink_targets() {
        use std::os::unix::fs::symlink;

        let path = unique_temp_path("temp_symlink");
        let target = unique_temp_path("temp_symlink_target");
        fs::write(&target, b"preserve-target").unwrap();
        let temp_path = path.parent().unwrap().join(format!(
            ".{}.tmp.{}",
            path.file_name().unwrap().to_str().unwrap(),
            std::process::id()
        ));
        symlink(&target, &temp_path).unwrap();

        let result = create_temp_snapshot_file(&temp_path);

        assert!(matches!(result, Err(StorageError::Io(_))));
        assert_eq!(fs::read(&target).unwrap(), b"preserve-target");
        assert!(fs::symlink_metadata(&temp_path)
            .unwrap()
            .file_type()
            .is_symlink());

        fs::remove_file(&temp_path).unwrap();
        fs::remove_file(&target).unwrap();
    }

    #[test]
    fn atomic_file_storage_enforces_0o600_and_decode_limit() {
        let path = unique_temp_path("atomic_perm_limit");
        let mut store = AtomicFileStorage::open(&path).unwrap();
        store
            .apply_batch(vec![BatchOp::Put {
                namespace: StorageNamespace::Metadata,
                key: b"k".to_vec(),
                value: b"v".to_vec(),
            }])
            .unwrap();

        #[cfg(unix)]
        {
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let tmp_path = path.parent().unwrap().join(format!(
            ".{}.tmp.{}",
            path.file_name().unwrap().to_str().unwrap(),
            std::process::id()
        ));
        assert!(!tmp_path.exists());

        let oversized = vec![0u8; 32];
        assert_eq!(
            decode_snapshot_entries(&oversized, 16),
            Err(StorageError::Corruption)
        );

        let _ = fs::remove_file(&path);
    }
}
