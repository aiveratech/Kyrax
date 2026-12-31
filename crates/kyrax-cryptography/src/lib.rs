//! # kyrax-cryptography
//!
//! Wrappers around peer-reviewed cryptographic libraries (`sha2`, `ed25519-dalek`).
//! KYRAX strictly prohibits inventing custom cryptographic algorithms.
//!
//! Security policy:
//! - Secret/private keys MUST NEVER implement `Display` or `Debug` printing raw key bytes.
//! - Key generation relies exclusively on OS-backed CSPRNG (`OsRng`).

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use kyrax_types::{Address, Hash256};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use thiserror::Error;

#[cfg(feature = "bls-qc")]
pub mod bls;

pub const PUBLIC_KEY_LEN: usize = 32;
pub const SIGNATURE_LEN: usize = 64;

/// Domain-separated SHA-256 hash helper using audited `sha2` crate.
pub fn sha256(data: &[u8]) -> Hash256 {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let result = hasher.finalize();
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&result);
    Hash256::from_bytes(bytes)
}

/// Domain-separated hash preventing cross-context collisions (e.g. TX vs BlockHeader vs Vote).
pub fn sha256_domain(domain: &[u8], payload: &[u8]) -> Hash256 {
    let mut hasher = Sha256::new();
    hasher.update((domain.len() as u32).to_le_bytes());
    hasher.update(domain);
    hasher.update(payload);
    let result = hasher.finalize();
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&result);
    Hash256::from_bytes(bytes)
}

/// Ed25519 public key wrapper.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PublicKey(pub [u8; PUBLIC_KEY_LEN]);

impl PublicKey {
    pub fn derive_address(&self) -> Address {
        let digest = sha256_domain(b"KYRAX_ADDR_V1", &self.0);
        Address::from_bytes(*digest.as_bytes())
    }

    pub fn verify(&self, message: &[u8], signature: &DigitalSignature) -> Result<(), CryptoError> {
        let verifying_key =
            VerifyingKey::from_bytes(&self.0).map_err(|_| CryptoError::InvalidPublicKey)?;
        let sig = Signature::from_bytes(&signature.0);
        verifying_key
            .verify_strict(message, &sig)
            .map_err(|_| CryptoError::SignatureVerificationFailed)
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PublicKey({}..)", &self.derive_address().to_hex()[..12])
    }
}

/// Ed25519 detached signature wrapper.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DigitalSignature(#[serde(with = "serde_sig")] pub [u8; SIGNATURE_LEN]);

mod serde_sig {
    use super::SIGNATURE_LEN;
    use serde::de::{self, SeqAccess, Visitor};
    use serde::{Deserializer, Serializer};
    use std::fmt;

    struct SigVisitor;

    impl<'de> Visitor<'de> for SigVisitor {
        type Value = [u8; SIGNATURE_LEN];

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "exactly {SIGNATURE_LEN} signature bytes")
        }

        fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
            v.try_into().map_err(|_| E::invalid_length(v.len(), &self))
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut out = [0u8; SIGNATURE_LEN];
            for (i, slot) in out.iter_mut().enumerate() {
                *slot = seq
                    .next_element()?
                    .ok_or_else(|| de::Error::invalid_length(i, &self))?;
            }
            if seq.next_element::<u8>()?.is_some() {
                return Err(de::Error::invalid_length(SIGNATURE_LEN + 1, &self));
            }
            Ok(out)
        }
    }

    pub fn serialize<S: Serializer>(bytes: &[u8; SIGNATURE_LEN], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(bytes)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; SIGNATURE_LEN], D::Error> {
        d.deserialize_bytes(SigVisitor)
    }
}

/// In-memory Ed25519 keypair with redacted `Debug` output to prevent secret leakage in logs.
pub struct KeyPair {
    signing_key: SigningKey,
}

impl KeyPair {
    pub fn generate() -> Self {
        let mut csprng = OsRng;
        Self {
            signing_key: SigningKey::generate(&mut csprng),
        }
    }

    /// Reconstructs an Ed25519 keypair from a 32-byte seed (for deterministic tests or
    /// externally managed secret stores; never hardcode or log raw seed bytes).
    pub fn from_seed_bytes(seed: [u8; 32]) -> Self {
        Self {
            signing_key: SigningKey::from_bytes(&seed),
        }
    }

    pub fn public_key(&self) -> PublicKey {
        PublicKey(self.signing_key.verifying_key().to_bytes())
    }

    pub fn sign(&self, message: &[u8]) -> DigitalSignature {
        let sig = self.signing_key.sign(message);
        DigitalSignature(sig.to_bytes())
    }
}

impl fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyPair")
            .field("public_key", &self.public_key())
            .field("secret_key", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("invalid Ed25519 public key bytes")]
    InvalidPublicKey,
    #[error("digital signature verification failed")]
    SignatureVerificationFailed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domain_separation_changes_digest() {
        let a = sha256_domain(b"TX", b"payload");
        let b = sha256_domain(b"BLOCK", b"payload");
        assert_ne!(a, b);
    }

    #[test]
    fn ed25519_sign_and_verify_roundtrip() {
        let kp = KeyPair::generate();
        let msg = b"kyrax-phase1-test-message";
        let sig = kp.sign(msg);
        assert!(kp.public_key().verify(msg, &sig).is_ok());
        assert_eq!(
            kp.public_key().verify(b"tampered", &sig).unwrap_err(),
            CryptoError::SignatureVerificationFailed
        );

        // Non-canonical signature (S >= L or flipped high bits) must be rejected by verify_strict
        let mut malleable = sig;
        malleable.0[63] |= 0x80;
        assert_eq!(
            kp.public_key().verify(msg, &malleable).unwrap_err(),
            CryptoError::SignatureVerificationFailed
        );
    }

    #[test]
    fn keypair_debug_redacts_secret() {
        let kp = KeyPair::generate();
        let rendered = format!("{kp:?}");
        assert!(rendered.contains("REDACTED"));
    }

    #[test]
    fn signature_bincode_roundtrip_and_length_bounds() {
        let kp = KeyPair::generate();
        let sig = kp.sign(b"kyrax-serde-sig-test");
        let encoded = bincode::serialize(&sig).unwrap();
        let decoded: DigitalSignature = bincode::deserialize(&encoded).unwrap();
        assert_eq!(sig.0, decoded.0);

        // Empty and truncated raw bincode inputs MUST fail cleanly
        assert!(bincode::deserialize::<DigitalSignature>(&[]).is_err());
        assert!(bincode::deserialize::<DigitalSignature>(&encoded[..10]).is_err());

        // Wrong-length byte payloads (0, 32, 63, 65 bytes) MUST fail cleanly
        for bad_len in [0usize, 32, SIGNATURE_LEN - 1, SIGNATURE_LEN + 1] {
            let payload = bincode::serialize(&vec![0xaa_u8; bad_len]).unwrap();
            assert!(
                bincode::deserialize::<DigitalSignature>(&payload).is_err(),
                "expected deserialization error for len={bad_len}"
            );
        }

        // Large oversized payload (128 KiB) MUST fail cleanly
        let huge_payload = bincode::serialize(&vec![0xbb_u8; 128 * 1024]).unwrap();
        assert!(bincode::deserialize::<DigitalSignature>(&huge_payload).is_err());
    }
}
