//! # kyrax-validator::key_manager
//!
//! Pluggable validator key management boundaries:
//! - `KeyManager`: signing interface isolated from raw private-key exposure.
//! - `EphemeralKeyManager`: memory-only key for tests and local ephemeral simulations.
//! - `FileKeyManager`: local devnet-only file keystore enforcing `0o600` Unix permissions,
//!   atomic write-to-temp + `sync_all()` + rename, SHA-256 checksum verification, and atomic backup.
//! - `HsmProvider` / `ExternalHsmKeyManager`: production boundary requiring an external HSM/KMS
//!   signer (no raw secret keys in config or disk files).

use crate::ValidatorError;
use kyrax_cryptography::{DigitalSignature, KeyPair, PublicKey};
use kyrax_types::Address;
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

const KEY_FILE_MAGIC: &[u8; 8] = b"KYXKEY01";
const SEED_LEN: usize = 32;
const CHECKSUM_LEN: usize = 32;
const KEY_FILE_TOTAL_LEN: usize = KEY_FILE_MAGIC.len() + CHECKSUM_LEN + SEED_LEN;

fn wipe_bytes(buf: &mut [u8]) {
    for byte in buf.iter_mut() {
        *byte = 0;
    }
    std::hint::black_box(buf);
}

/// Identifies the security tier backing a validator signing key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyBackendKind {
    EphemeralMemory,
    DevnetFile,
    ExternalHsm,
}

/// Abstract validator key manager. Implementations MUST NOT expose secret key bytes
/// via `Debug`, `Display`, logs, or RPC interfaces.
pub trait KeyManager: Send + Sync {
    fn public_key(&self) -> PublicKey;
    fn address(&self) -> Address {
        self.public_key().derive_address()
    }
    fn sign_digest(&self, digest: &[u8]) -> Result<DigitalSignature, ValidatorError>;
    fn backend_kind(&self) -> KeyBackendKind;
}

/// Memory-only ephemeral key manager for unit tests and devnet simulations.
pub struct EphemeralKeyManager {
    keypair: KeyPair,
}

impl EphemeralKeyManager {
    pub fn generate() -> Self {
        Self {
            keypair: KeyPair::generate(),
        }
    }

    pub fn from_keypair(keypair: KeyPair) -> Self {
        Self { keypair }
    }
}

impl fmt::Debug for EphemeralKeyManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EphemeralKeyManager")
            .field("public_key", &self.public_key())
            .field("secret_key", &"[REDACTED]")
            .finish()
    }
}

impl KeyManager for EphemeralKeyManager {
    fn public_key(&self) -> PublicKey {
        self.keypair.public_key()
    }

    fn sign_digest(&self, digest: &[u8]) -> Result<DigitalSignature, ValidatorError> {
        Ok(self.keypair.sign(digest))
    }

    fn backend_kind(&self) -> KeyBackendKind {
        KeyBackendKind::EphemeralMemory
    }
}

/// Local devnet file-backed Ed25519 keystore.
///
/// Format: `KYXKEY01 (8B) || SHA-256(seed) (32B) || seed (32B)`.
/// Enforces `0o600` permissions on Unix, atomic rename + `sync_all()`, and fail-closed
/// checksum verification. NOT intended for Mainnet or real economic value.
pub struct FileKeyManager {
    path: PathBuf,
    keypair: KeyPair,
}

impl fmt::Debug for FileKeyManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileKeyManager")
            .field("path", &self.path)
            .field("public_key", &self.public_key())
            .field("secret_key", &"[REDACTED]")
            .finish()
    }
}

impl FileKeyManager {
    /// Loads an existing validated key file, or atomically creates a new `0o600` key file
    /// using OS CSPRNG if the file does not exist.
    pub fn load_or_create(path: impl AsRef<Path>) -> Result<Self, ValidatorError> {
        let path = path.as_ref().to_path_buf();
        if path.exists() {
            Self::load(&path)
        } else {
            let mut seed = [0u8; SEED_LEN];
            OsRng.fill_bytes(&mut seed);
            let write_res = write_key_file_atomic(&path, &seed);
            let keypair = KeyPair::from_seed_bytes(seed);
            wipe_bytes(&mut seed);
            write_res?;
            Ok(Self { path, keypair })
        }
    }

    /// Loads and strictly validates permissions, magic header, length, and SHA-256 checksum.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ValidatorError> {
        let path = path.as_ref().to_path_buf();
        verify_key_file_permissions(&path)?;

        let mut raw = Vec::new();
        File::open(&path)
            .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?
            .take(KEY_FILE_TOTAL_LEN as u64 + 1)
            .read_to_end(&mut raw)
            .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;

        if raw.len() != KEY_FILE_TOTAL_LEN || &raw[..KEY_FILE_MAGIC.len()] != KEY_FILE_MAGIC {
            return Err(ValidatorError::KeyFileCorrupted);
        }

        let checksum_start = KEY_FILE_MAGIC.len();
        let seed_start = checksum_start + CHECKSUM_LEN;
        let stored_checksum = &raw[checksum_start..seed_start];
        let seed_slice = &raw[seed_start..];
        let computed = Sha256::digest(seed_slice);
        if computed.as_slice() != stored_checksum {
            return Err(ValidatorError::KeyFileCorrupted);
        }

        let mut seed = [0u8; SEED_LEN];
        seed.copy_from_slice(seed_slice);
        let keypair = KeyPair::from_seed_bytes(seed);
        wipe_bytes(&mut seed);
        wipe_bytes(&mut raw);
        Ok(Self { path, keypair })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Creates an atomic, `0o600`, checksummed backup copy of the key file by copying
    /// and verifying the persisted source file bytes directly (never exposes seed in logs).
    pub fn backup_to(&self, backup_path: impl AsRef<Path>) -> Result<(), ValidatorError> {
        let backup_path = backup_path.as_ref();
        verify_key_file_permissions(&self.path)?;

        let mut raw = Vec::new();
        File::open(&self.path)
            .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?
            .take(KEY_FILE_TOTAL_LEN as u64 + 1)
            .read_to_end(&mut raw)
            .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
        if raw.len() != KEY_FILE_TOTAL_LEN || &raw[..KEY_FILE_MAGIC.len()] != KEY_FILE_MAGIC {
            return Err(ValidatorError::KeyFileCorrupted);
        }
        let seed_start = KEY_FILE_MAGIC.len() + CHECKSUM_LEN;
        let computed = Sha256::digest(&raw[seed_start..]);
        if computed.as_slice() != &raw[KEY_FILE_MAGIC.len()..seed_start] {
            return Err(ValidatorError::KeyFileCorrupted);
        }

        let mut seed = [0u8; SEED_LEN];
        seed.copy_from_slice(&raw[seed_start..]);
        let res = write_key_file_atomic(backup_path, &seed);
        wipe_bytes(&mut seed);
        wipe_bytes(&mut raw);
        res
    }
}

impl KeyManager for FileKeyManager {
    fn public_key(&self) -> PublicKey {
        self.keypair.public_key()
    }

    fn sign_digest(&self, digest: &[u8]) -> Result<DigitalSignature, ValidatorError> {
        Ok(self.keypair.sign(digest))
    }

    fn backend_kind(&self) -> KeyBackendKind {
        KeyBackendKind::DevnetFile
    }
}

/// Non-secret configuration for an external HSM/KMS signer backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HsmConfig {
    pub provider_name: String,
    pub endpoint: String,
    pub key_id: String,
}

/// Integration trait implemented by hardware security modules or cloud KMS adapters.
pub trait HsmProvider: Send + Sync {
    fn config(&self) -> &HsmConfig;
    fn public_key(&self) -> Result<PublicKey, ValidatorError>;
    fn sign_digest(&self, digest: &[u8]) -> Result<DigitalSignature, ValidatorError>;
}

/// Production-oriented key manager delegating signing to an external `HsmProvider`.
pub struct ExternalHsmKeyManager {
    provider: Box<dyn HsmProvider>,
    cached_public_key: PublicKey,
}

impl ExternalHsmKeyManager {
    pub fn connect(provider: Box<dyn HsmProvider>) -> Result<Self, ValidatorError> {
        let cfg = provider.config();
        if cfg.provider_name.trim().is_empty()
            || cfg.endpoint.trim().is_empty()
            || cfg.key_id.trim().is_empty()
        {
            return Err(ValidatorError::HsmNotConfigured);
        }
        let cached_public_key = provider.public_key()?;
        Ok(Self {
            provider,
            cached_public_key,
        })
    }
}

impl KeyManager for ExternalHsmKeyManager {
    fn public_key(&self) -> PublicKey {
        self.cached_public_key
    }

    fn sign_digest(&self, digest: &[u8]) -> Result<DigitalSignature, ValidatorError> {
        self.provider.sign_digest(digest)
    }

    fn backend_kind(&self) -> KeyBackendKind {
        KeyBackendKind::ExternalHsm
    }
}

fn verify_key_file_permissions(path: &Path) -> Result<(), ValidatorError> {
    #[cfg(unix)]
    {
        let meta = fs::symlink_metadata(path)
            .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
        if meta.file_type().is_symlink() {
            return Err(ValidatorError::KeyManagerError(
                "validator key path must not be a symlink".into(),
            ));
        }
        let mode = meta.permissions().mode();
        if mode & 0o077 != 0 {
            return Err(ValidatorError::InsecureKeyPermissions(mode & 0o777));
        }
    }
    Ok(())
}

fn write_key_file_atomic(path: &Path, seed: &[u8; SEED_LEN]) -> Result<(), ValidatorError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;

    let tmp_name = format!(
        ".{}.key.tmp.{}",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("validator"),
        std::process::id()
    );
    let tmp_path = parent.join(tmp_name);

    let checksum = Sha256::digest(seed);
    let write_result = (|| -> Result<(), ValidatorError> {
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(true);
        #[cfg(unix)]
        options.mode(0o600);

        let mut file = options
            .open(&tmp_path)
            .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
        #[cfg(unix)]
        {
            let perms = fs::Permissions::from_mode(0o600);
            file.set_permissions(perms)
                .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
        }

        file.write_all(KEY_FILE_MAGIC)
            .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
        file.write_all(&checksum)
            .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
        file.write_all(seed)
            .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
        file.sync_all()
            .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
        drop(file);

        fs::rename(&tmp_path, path).map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    let dir = File::open(parent).map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
    dir.sync_all()
        .map_err(|e| ValidatorError::KeyManagerError(e.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("kyrax_km_{label}_{nanos}"))
    }

    #[test]
    fn file_key_manager_enforces_permissions_backup_and_corruption_checks() {
        let dir = unique_dir("file_km");
        let key_path = dir.join("validator.key");
        let backup_path = dir.join("validator.key.bak");

        let km = FileKeyManager::load_or_create(&key_path).unwrap();
        assert_eq!(km.backend_kind(), KeyBackendKind::DevnetFile);
        assert!(format!("{km:?}").contains("REDACTED"));

        #[cfg(unix)]
        {
            let mode = fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Reloading yields identical public key & address
        let reloaded = FileKeyManager::load(&key_path).unwrap();
        assert_eq!(km.address(), reloaded.address());

        // Atomic backup produces valid identical key file
        km.backup_to(&backup_path).unwrap();
        let from_backup = FileKeyManager::load(&backup_path).unwrap();
        assert_eq!(km.address(), from_backup.address());

        // Overly permissive file mode (0o644) MUST be rejected
        #[cfg(unix)]
        {
            fs::set_permissions(&backup_path, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(matches!(
                FileKeyManager::load(&backup_path),
                Err(ValidatorError::InsecureKeyPermissions(0o644))
            ));
        }

        // Flipping a byte triggers fail-closed corruption rejection
        let mut raw = fs::read(&key_path).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0x01;
        fs::write(&key_path, raw).unwrap();
        assert_eq!(
            FileKeyManager::load(&key_path).err(),
            Some(ValidatorError::KeyFileCorrupted)
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn external_hsm_manager_rejects_empty_configuration() {
        struct EmptyHsm(HsmConfig);
        impl HsmProvider for EmptyHsm {
            fn config(&self) -> &HsmConfig {
                &self.0
            }
            fn public_key(&self) -> Result<PublicKey, ValidatorError> {
                Ok(KeyPair::generate().public_key())
            }
            fn sign_digest(&self, _digest: &[u8]) -> Result<DigitalSignature, ValidatorError> {
                Err(ValidatorError::HsmNotConfigured)
            }
        }

        let err = ExternalHsmKeyManager::connect(Box::new(EmptyHsm(HsmConfig {
            provider_name: "".into(),
            endpoint: "hsm://local".into(),
            key_id: "key-1".into(),
        })))
        .err();
        assert_eq!(err, Some(ValidatorError::HsmNotConfigured));
    }

    #[cfg(unix)]
    #[test]
    fn file_key_manager_rejects_symlink_on_unix() {
        let dir = unique_dir("symlink_reject");
        let _ = fs::remove_dir_all(&dir);
        let key_path = dir.join("validator.key");
        let link_path = dir.join("validator_link.key");

        let _ = FileKeyManager::load_or_create(&key_path).unwrap();
        std::os::unix::fs::symlink(&key_path, &link_path).unwrap();
        assert!(FileKeyManager::load(&link_path).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
