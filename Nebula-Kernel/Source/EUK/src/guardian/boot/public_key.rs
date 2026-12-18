//! Public-key metadata. Public keys only; private signing keys never appear in
//! the kernel repository or in any A1 type.
//! SPDX-License-Identifier: Apache-2.0
//!
//! A `PublicKey` is created `Untrusted`. Only a successful, authorised
//! enrollment through the trust anchor and key store marks it `Trusted`, and
//! only the key store can mark it `Revoked`. Fields are private so a key cannot
//! promote itself.

use super::error::{BootTrustError, Result};
use super::signature::SignatureAlgorithm;
use super::validation::validate_key_id;

pub const KEY_ID_LEN: usize = 16;
/// Largest public key A1 handles (uncompressed P-256 point).
pub const MAX_KEY_LEN: usize = 65;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyId([u8; KEY_ID_LEN]);

impl KeyId {
    pub const fn new(bytes: [u8; KEY_ID_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; KEY_ID_LEN] {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum KeyUsage {
    /// May verify kernel-image signatures.
    ImageSigning = 1,
    /// Root key of a trust anchor; may authorise enrollment, never signs images.
    TrustAnchorRoot = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustStatus {
    /// Not enrolled through a trust anchor. Never usable.
    Untrusted,
    Trusted,
    /// Permanently withdrawn. Never usable again.
    Revoked,
}

#[derive(Debug, Clone, Copy)]
pub struct PublicKey {
    id: KeyId,
    alg: SignatureAlgorithm,
    bytes: [u8; MAX_KEY_LEN],
    len: u8,
    usage: KeyUsage,
    status: TrustStatus,
    version: u32,
}

impl PublicKey {
    /// Validates and builds an `Untrusted` key. Rejects: all-zero id, wrong key
    /// length for the algorithm, all-zero key material, a non-uncompressed
    /// ECDSA point prefix, and key version 0.
    pub fn new(
        id: KeyId,
        alg: SignatureAlgorithm,
        key: &[u8],
        usage: KeyUsage,
        version: u32,
    ) -> Result<Self> {
        validate_key_id(&id)?;
        if version == 0 {
            return Err(BootTrustError::InvalidKey);
        }
        if key.len() != alg.public_key_len() {
            return Err(BootTrustError::InvalidKey);
        }
        if key.iter().all(|b| *b == 0) {
            return Err(BootTrustError::InvalidKey);
        }
        if alg == SignatureAlgorithm::EcdsaP256Sha256 && key.first() != Some(&0x04) {
            return Err(BootTrustError::InvalidKey);
        }
        let mut bytes = [0u8; MAX_KEY_LEN];
        let dst = bytes
            .get_mut(..key.len())
            .ok_or(BootTrustError::InvalidKey)?;
        dst.copy_from_slice(key);
        Ok(Self {
            id,
            alg,
            bytes,
            len: u8::try_from(key.len()).map_err(|_| BootTrustError::InvalidKey)?,
            usage,
            status: TrustStatus::Untrusted,
            version,
        })
    }

    pub fn id(&self) -> &KeyId {
        &self.id
    }

    pub fn algorithm(&self) -> SignatureAlgorithm {
        self.alg
    }

    pub fn key_len(&self) -> usize {
        usize::from(self.len)
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.key_len()).unwrap_or(&[])
    }

    pub fn usage(&self) -> KeyUsage {
        self.usage
    }

    pub fn status(&self) -> TrustStatus {
        self.status
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    /// Same algorithm and identical key bytes (regardless of id or status).
    pub(super) fn same_material(&self, other: &PublicKey) -> bool {
        self.alg == other.alg && self.as_bytes() == other.as_bytes()
    }

    /// Only the boot module (trust anchor / key store) may change trust status.
    pub(super) fn set_status(&mut self, status: TrustStatus) {
        self.status = status;
    }
}
