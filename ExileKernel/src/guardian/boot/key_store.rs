//! Bounded trust-key registry.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Fixed capacity, linear deterministic lookup, no allocation. Keys enter only
//! through `enroll`, which requires an `EnrollmentToken` produced by the trust
//! anchor, so nothing becomes trusted merely by being present in memory.
//! Entries are never replaced or removed: a revoked key stays in its slot as
//! `Revoked`, which also blocks re-enrolling the same id or key material.

use super::error::{BootTrustError, Result};
use super::public_key::{KeyId, KeyUsage, PublicKey, TrustStatus};
use super::trust_anchor::{EnrollmentToken, TrustAnchorId};

/// Maximum number of keys (trusted or revoked) one store can hold.
pub const MAX_KEYS: usize = 8;

#[derive(Debug)]
pub struct KeyStore {
    anchor: TrustAnchorId,
    slots: [Option<PublicKey>; MAX_KEYS],
}

impl KeyStore {
    /// An empty store bound to one trust anchor.
    pub const fn new(anchor: TrustAnchorId) -> Self {
        Self {
            anchor,
            slots: [None; MAX_KEYS],
        }
    }

    pub fn anchor_id(&self) -> &TrustAnchorId {
        &self.anchor
    }

    pub const fn capacity(&self) -> usize {
        MAX_KEYS
    }

    pub fn len(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Adds the key carried by `token` as `Trusted`. The token must come from
    /// this store's anchor; the enrolled key is the one the anchor authorised,
    /// never a caller-supplied substitute. Rejects duplicates (same id OR same
    /// key material, including revoked entries) and a full store. Never
    /// replaces an entry.
    pub fn enroll(&mut self, token: EnrollmentToken) -> Result<()> {
        let (anchor, mut key) = token.into_parts();
        if anchor != self.anchor {
            return Err(BootTrustError::Unauthorized);
        }
        if key.usage() != KeyUsage::ImageSigning || key.status() != TrustStatus::Untrusted {
            return Err(BootTrustError::InvalidKey);
        }
        for existing in self.slots.iter().flatten() {
            if existing.id() == key.id() || existing.same_material(&key) {
                return Err(BootTrustError::DuplicateKey);
            }
        }
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.is_none())
            .ok_or(BootTrustError::CapacityExhausted)?;
        key.set_status(TrustStatus::Trusted);
        *slot = Some(key);
        Ok(())
    }

    /// Marks a key revoked. Revocation only removes trust, so it needs no
    /// token; it is idempotent. Unknown ids are an error.
    pub fn revoke(&mut self, id: &KeyId) -> Result<()> {
        let key = self
            .slots
            .iter_mut()
            .flatten()
            .find(|k| k.id() == id)
            .ok_or(BootTrustError::UnknownKey)?;
        key.set_status(TrustStatus::Revoked);
        Ok(())
    }

    /// Returns the entry whatever its status (for diagnostics).
    pub fn lookup(&self, id: &KeyId) -> Result<&PublicKey> {
        self.slots
            .iter()
            .flatten()
            .find(|k| k.id() == id)
            .ok_or(BootTrustError::UnknownKey)
    }

    /// Returns the key only if it is present, `Trusted`, and an image-signing key.
    pub fn lookup_trusted(&self, id: &KeyId) -> Result<&PublicKey> {
        let key = self.lookup(id)?;
        match key.status() {
            TrustStatus::Trusted => {}
            TrustStatus::Revoked => return Err(BootTrustError::RevokedKey),
            TrustStatus::Untrusted => return Err(BootTrustError::UntrustedKey),
        }
        if key.usage() != KeyUsage::ImageSigning {
            return Err(BootTrustError::UntrustedKey);
        }
        Ok(key)
    }
}
