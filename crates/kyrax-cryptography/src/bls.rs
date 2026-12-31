//! # kyrax-cryptography::bls
//!
//! Optional `bls-qc` feature module wrapping the audited `blst` library for
//! BLS12-381 (`min_sig` mode: 48-byte G1 signatures, 96-byte G2 public keys).
//!
//! Security policy:
//! - Uses `OsRng` for key generation IKM and zeroizes temporary seed bytes immediately.
//! - Secret keys MUST NEVER implement `Display` or print raw bytes in `Debug`.
//! - Every validator BLS public key MUST pass Proof-of-Possession (`verify_pop`) at
//!   genesis or validator registration to prevent rogue-key attacks before participating
//!   in `verify_fast_aggregate`.

use blst::min_sig::{
    AggregateSignature, PublicKey as BlstPublicKey, SecretKey as BlstSecretKey,
    Signature as BlstSignature,
};
use blst::BLST_ERROR;
use rand::rngs::OsRng;
use rand::RngCore;
use std::fmt;
use thiserror::Error;
use zeroize::Zeroize;

/// Compressed BLS12-381 G2 public key byte length (`min_sig` mode).
pub const BLS_PUBLIC_KEY_LEN: usize = 96;

/// Compressed BLS12-381 G1 signature byte length (`min_sig` mode).
pub const BLS_SIGNATURE_LEN: usize = 48;

/// Domain separation tag for validator Proof-of-Possession signatures.
pub const DST_BLS_POP_V1: &[u8] = b"BLS_POP_BLS12381G1_XMD:SHA-256_SSWU_RO_KYRAX_POP_V1_";

/// Compressed BLS12-381 G2 public key wrapper.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlsPublicKey(pub [u8; BLS_PUBLIC_KEY_LEN]);

impl BlsPublicKey {
    /// Parses and subgroup-checks a compressed 96-byte G2 public key.
    pub fn to_blst(&self) -> Result<BlstPublicKey, BlsError> {
        let pk = BlstPublicKey::from_bytes(&self.0).map_err(|_| BlsError::InvalidPublicKey)?;
        pk.validate().map_err(|_| BlsError::InvalidPublicKey)?;
        Ok(pk)
    }

    /// Verifies a single BLS signature under domain separation tag `dst`.
    pub fn verify(
        &self,
        message: &[u8],
        signature: &BlsSignature,
        dst: &[u8],
    ) -> Result<(), BlsError> {
        let pk = self.to_blst()?;
        let sig = signature.to_blst()?;
        match sig.verify(true, message, dst, &[], &pk, true) {
            BLST_ERROR::BLST_SUCCESS => Ok(()),
            _ => Err(BlsError::VerificationFailed),
        }
    }

    /// Verifies Proof of Possession (PoP) over the validator's compressed public key bytes
    /// to prevent rogue-key attacks during genesis or validator registration.
    pub fn verify_pop(&self, pop: &BlsSignature) -> Result<(), BlsError> {
        self.verify(&self.0, pop, DST_BLS_POP_V1)
    }
}

impl fmt::Debug for BlsPublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlsPublicKey({:02x}{:02x}..)", self.0[0], self.0[1])
    }
}

/// Compressed BLS12-381 G1 signature wrapper.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct BlsSignature(pub [u8; BLS_SIGNATURE_LEN]);

impl BlsSignature {
    /// Parses and subgroup-checks a compressed 48-byte G1 signature.
    pub fn to_blst(&self) -> Result<BlstSignature, BlsError> {
        let sig = BlstSignature::from_bytes(&self.0).map_err(|_| BlsError::InvalidSignature)?;
        sig.validate(true)
            .map_err(|_| BlsError::InvalidSignature)?;
        Ok(sig)
    }
}

impl fmt::Debug for BlsSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlsSignature([48-byte BLS12-381])")
    }
}

/// In-memory BLS12-381 validator keypair with redacted `Debug` output.
pub struct BlsKeyPair {
    secret: BlstSecretKey,
}

impl BlsKeyPair {
    /// Generates a new BLS12-381 keypair using OS-backed CSPRNG (`OsRng`).
    pub fn generate() -> Result<Self, BlsError> {
        let mut ikm = [0u8; 32];
        OsRng.fill_bytes(&mut ikm);
        let res = BlstSecretKey::key_gen(&ikm, &[]).map_err(|_| BlsError::KeyGenerationFailed);
        ikm.zeroize();
        Ok(Self { secret: res? })
    }

    pub fn public_key(&self) -> BlsPublicKey {
        BlsPublicKey(self.secret.sk_to_pk().to_bytes())
    }

    pub fn sign(&self, message: &[u8], dst: &[u8]) -> BlsSignature {
        let sig = self.secret.sign(message, dst, &[]);
        BlsSignature(sig.to_bytes())
    }

    /// Produces a Proof-of-Possession signature binding this secret key to its public key.
    pub fn prove_possession(&self) -> BlsSignature {
        let pk_bytes = self.public_key().0;
        self.sign(&pk_bytes, DST_BLS_POP_V1)
    }
}

impl fmt::Debug for BlsKeyPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlsKeyPair")
            .field("public_key", &self.public_key())
            .field("secret_key", &"[REDACTED]")
            .finish()
    }
}

/// Aggregates one or more validated BLS12-381 G1 signatures into a single 48-byte signature.
pub fn aggregate_signatures(signatures: &[BlsSignature]) -> Result<BlsSignature, BlsError> {
    let Some((first, rest)) = signatures.split_first() else {
        return Err(BlsError::EmptySignerSet);
    };
    let first_blst = first.to_blst()?;
    let mut agg = AggregateSignature::from_signature(&first_blst);
    for sig in rest {
        let s = sig.to_blst()?;
        agg.add_signature(&s, true)
            .map_err(|_| BlsError::AggregationFailed)?;
    }
    Ok(BlsSignature(agg.to_signature().to_bytes()))
}

/// Verifies a fast-aggregate BLS12-381 signature over a shared `message` under `dst`.
/// Callers MUST ensure every public key in `public_keys` passed `verify_pop` on registration.
pub fn verify_fast_aggregate(
    public_keys: &[BlsPublicKey],
    message: &[u8],
    agg_sig: &BlsSignature,
    dst: &[u8],
) -> Result<(), BlsError> {
    if public_keys.is_empty() {
        return Err(BlsError::EmptySignerSet);
    }
    let validated_pks: Vec<BlstPublicKey> = public_keys
        .iter()
        .map(BlsPublicKey::to_blst)
        .collect::<Result<_, _>>()?;
    let pk_refs: Vec<&BlstPublicKey> = validated_pks.iter().collect();
    let sig = agg_sig.to_blst()?;
    match sig.fast_aggregate_verify(true, message, dst, &pk_refs) {
        BLST_ERROR::BLST_SUCCESS => Ok(()),
        _ => Err(BlsError::VerificationFailed),
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum BlsError {
    #[error("BLS key generation failed")]
    KeyGenerationFailed,
    #[error("invalid BLS12-381 public key bytes or subgroup check failed")]
    InvalidPublicKey,
    #[error("invalid BLS12-381 signature bytes or subgroup check failed")]
    InvalidSignature,
    #[error("cannot aggregate or verify an empty signer set")]
    EmptySignerSet,
    #[error("BLS signature aggregation failed")]
    AggregationFailed,
    #[error("BLS signature verification failed")]
    VerificationFailed,
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_DST: &[u8] = b"BLS_SIG_BLS12381G1_XMD:SHA-256_SSWU_RO_KYRAX_TEST_V1_";

    #[test]
    fn bls_pop_and_fast_aggregate_roundtrip() {
        let keys: Vec<BlsKeyPair> = (0..4).map(|_| BlsKeyPair::generate().unwrap()).collect();
        let pks: Vec<BlsPublicKey> = keys.iter().map(BlsKeyPair::public_key).collect();

        for (kp, pk) in keys.iter().zip(pks.iter()) {
            let pop = kp.prove_possession();
            assert!(pk.verify_pop(&pop).is_ok());
        }

        let msg = b"kyrax-block-vote-digest";
        let sigs: Vec<BlsSignature> = keys.iter().map(|kp| kp.sign(msg, TEST_DST)).collect();
        let agg = aggregate_signatures(&sigs).unwrap();

        assert!(verify_fast_aggregate(&pks, msg, &agg, TEST_DST).is_ok());
        assert_eq!(
            verify_fast_aggregate(&pks, b"tampered", &agg, TEST_DST).unwrap_err(),
            BlsError::VerificationFailed
        );
        assert_eq!(
            verify_fast_aggregate(&pks, msg, &agg, b"OTHER_DST").unwrap_err(),
            BlsError::VerificationFailed
        );
    }

    #[test]
    fn bls_keypair_debug_redacts_secret() {
        let kp = BlsKeyPair::generate().unwrap();
        assert!(format!("{kp:?}").contains("REDACTED"));
    }
}
