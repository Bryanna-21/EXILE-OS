//! Root-of-trust interface.
//! SPDX-License-Identifier: Apache-2.0
//!
//! HOW TRUST IS ESTABLISHED (outside the kernel)
//! ---------------------------------------------
//! A trust anchor's root public key is only meaningful if it reached the kernel
//! through something the kernel does not itself control: a measured/verified
//! firmware or bootloader stage, or an offline signing ceremony whose output the
//! loader delivers. A key that is merely compiled into the kernel image proves
//! nothing, because an attacker who can replace the image can replace the key.
//! `TrustAnchor::provision` therefore REFUSES `ProvisioningEvidence::None` and
//! `ProvisioningEvidence::EmbeddedInKernelImage`.
//!
//! LIMIT: A1 cannot verify the evidence claim itself. The caller that holds the
//! out-of-kernel trust (a future verified bootloader stage) asserts it, and the
//! claim is recorded. Today neither the Multiboot nor the UEFI loader supplies
//! such evidence, so no production path can provision an anchor yet. That is a
//! documented integration prerequisite, not a hidden default.
//!
//! Enrollment of signing keys is never automatic: it requires a signature by
//! the anchor's root key over the exact key record, checked through the
//! `SignatureVerifier`. With the production `FailClosedVerifier` no key can be
//! enrolled.

use super::error::{BootTrustError, Result};
use super::public_key::{KeyId, KeyUsage, PublicKey, TrustStatus};
use super::signature::{Signature, SignatureVerifier, StatementBuf, verify_signature};

pub const TRUST_ANCHOR_ID_LEN: usize = 16;
/// Maximum number of simultaneously registered trust anchors.
pub const MAX_TRUST_ANCHORS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrustAnchorId([u8; TRUST_ANCHOR_ID_LEN]);

impl TrustAnchorId {
    pub const fn new(bytes: [u8; TRUST_ANCHOR_ID_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; TRUST_ANCHOR_ID_LEN] {
        &self.0
    }
}

/// Where the root key's trust comes from. Only external sources are accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalSource {
    /// Delivered by firmware that itself verified it (e.g. a Secure Boot db entry).
    VerifiedFirmware,
    /// Delivered by a bootloader stage that was verified before it ran.
    VerifiedBootloader,
    /// Provisioned by an offline signing ceremony / operator process.
    OfflineCeremony,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProvisioningEvidence {
    /// No evidence of origin: refused.
    None,
    /// Key is embedded in the kernel image: refused (self-asserted trust).
    EmbeddedInKernelImage,
    /// Asserted by an out-of-kernel trusted stage. A1 records, but cannot check, this.
    External(ExternalSource),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorState {
    Active,
    Revoked,
}

#[derive(Debug, Clone, Copy)]
pub struct TrustAnchor {
    id: TrustAnchorId,
    root_key: PublicKey,
    source: ExternalSource,
    state: AnchorState,
}

/// Proof that the anchor authorised exactly one key record for one store. Can only be
/// created by `TrustAnchor::authorize_enrollment`; fields are private.
#[derive(Debug)]
pub struct EnrollmentToken {
    anchor: TrustAnchorId,
    key: PublicKey,
}

impl EnrollmentToken {
    /// Consumes the token. The key store enrolls exactly the key the anchor
    /// authorised (id, material, usage and version), never a caller-supplied one.
    pub(super) fn into_parts(self) -> (TrustAnchorId, PublicKey) {
        (self.anchor, self.key)
    }
}

/// Domain tag for enrollment statements (distinct from the image domain).
pub const ENROLL_STATEMENT_DOMAIN: &[u8] = b"EXILE-GUARDIAN-A1-ENROLL-V1\0";

/// Canonical bytes the root key must sign to enroll `key` under `anchor`.
pub(super) fn enrollment_statement(
    anchor: &TrustAnchorId,
    key: &PublicKey,
) -> Result<StatementBuf> {
    let mut s = StatementBuf::new();
    s.push(ENROLL_STATEMENT_DOMAIN)?;
    s.push(anchor.as_bytes())?;
    s.push(key.id().as_bytes())?;
    s.push(&[key.algorithm().id(), key.usage() as u8])?;
    s.push(&key.version().to_le_bytes())?;
    s.push(key.as_bytes())?;
    Ok(s)
}

/// Public so out-of-kernel signing tools and tests can produce the exact bytes.
pub fn enrollment_statement_bytes(
    anchor: &TrustAnchorId,
    key: &PublicKey,
    out: &mut [u8; 192],
) -> Result<usize> {
    let s = enrollment_statement(anchor, key)?;
    let bytes = s.as_bytes();
    let dst = out
        .get_mut(..bytes.len())
        .ok_or(BootTrustError::CapacityExhausted)?;
    dst.copy_from_slice(bytes);
    Ok(bytes.len())
}

impl TrustAnchor {
    /// Test fixture constructor only. Production A1 has no trust-anchor
    /// provisioning path until a verified loader supplies authenticated evidence.
    #[cfg(test)]
    pub(super) fn provision(
        id: TrustAnchorId,
        mut root_key: PublicKey,
        evidence: ProvisioningEvidence,
    ) -> Result<Self> {
        if id.as_bytes().iter().all(|b| *b == 0) {
            return Err(BootTrustError::InvalidTrustAnchor);
        }
        if root_key.usage() != KeyUsage::TrustAnchorRoot {
            return Err(BootTrustError::InvalidTrustAnchor);
        }
        if root_key.status() != TrustStatus::Untrusted {
            return Err(BootTrustError::InvalidTrustAnchor);
        }
        let source = match evidence {
            ProvisioningEvidence::None => return Err(BootTrustError::InvalidTrustAnchor),
            ProvisioningEvidence::EmbeddedInKernelImage => {
                return Err(BootTrustError::UntrustedKey);
            }
            ProvisioningEvidence::External(source) => source,
        };
        root_key.set_status(TrustStatus::Trusted);
        Ok(Self {
            id,
            root_key,
            source,
            state: AnchorState::Active,
        })
    }

    pub fn id(&self) -> &TrustAnchorId {
        &self.id
    }

    pub fn root_key_id(&self) -> &KeyId {
        self.root_key.id()
    }

    pub fn source(&self) -> ExternalSource {
        self.source
    }

    pub fn is_active(&self) -> bool {
        self.state == AnchorState::Active
    }

    /// Revocation is one-way.
    pub fn revoke(&mut self) {
        self.state = AnchorState::Revoked;
        self.root_key.set_status(TrustStatus::Revoked);
    }

    /// Checks that the anchor's root key signed the enrollment statement for
    /// `key`, and returns a single-use token the key store will accept.
    pub fn authorize_enrollment(
        &self,
        verifier: &dyn SignatureVerifier,
        key: &PublicKey,
        proof: &Signature,
    ) -> Result<EnrollmentToken> {
        if !self.is_active() {
            return Err(BootTrustError::InvalidTrustAnchor);
        }
        if key.usage() != KeyUsage::ImageSigning || key.status() != TrustStatus::Untrusted {
            return Err(BootTrustError::InvalidKey);
        }
        let statement = enrollment_statement(&self.id, key)?;
        verify_signature(
            verifier,
            &self.root_key,
            KeyUsage::TrustAnchorRoot,
            proof,
            statement.as_bytes(),
        )
        .map_err(|e| match e {
            BootTrustError::UnsupportedAlgorithm => e,
            BootTrustError::RevokedKey => e,
            _ => BootTrustError::Unauthorized,
        })?;
        Ok(EnrollmentToken {
            anchor: self.id,
            key: *key,
        })
    }
}

/// Bounded set of registered anchors.
#[derive(Debug)]
pub struct TrustAnchorRegistry {
    slots: [Option<TrustAnchor>; MAX_TRUST_ANCHORS],
}

impl Default for TrustAnchorRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl TrustAnchorRegistry {
    pub const fn new() -> Self {
        Self {
            slots: [None; MAX_TRUST_ANCHORS],
        }
    }

    pub fn len(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Rejects a duplicate anchor id, a duplicate root key id, and overflow.
    /// Never replaces an existing anchor.
    pub fn register(&mut self, anchor: TrustAnchor) -> Result<()> {
        for existing in self.slots.iter().flatten() {
            if existing.id == anchor.id || existing.root_key.id() == anchor.root_key.id() {
                return Err(BootTrustError::DuplicateTrustAnchor);
            }
            if existing.root_key.same_material(&anchor.root_key) {
                return Err(BootTrustError::DuplicateTrustAnchor);
            }
        }
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.is_none())
            .ok_or(BootTrustError::CapacityExhausted)?;
        *slot = Some(anchor);
        Ok(())
    }

    pub fn get(&self, id: &TrustAnchorId) -> Option<&TrustAnchor> {
        self.slots.iter().flatten().find(|a| a.id == *id)
    }

    /// Revokes a registered anchor. Unknown ids are an error.
    pub fn revoke(&mut self, id: &TrustAnchorId) -> Result<()> {
        let anchor = self
            .slots
            .iter_mut()
            .flatten()
            .find(|a| a.id == *id)
            .ok_or(BootTrustError::InvalidTrustAnchor)?;
        anchor.revoke();
        Ok(())
    }
}
