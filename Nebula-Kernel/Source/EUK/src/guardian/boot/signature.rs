//! Digital-signature interface. Verification is delegated; A1 has NO signature
//! implementation of its own.
//! SPDX-License-Identifier: Apache-2.0
//!
//! A1 deliberately ships no public-key cryptography. The repository has no
//! reviewed `no_std` signature library and the dependency policy forbids adding
//! one without approval, so the production verifier (`FailClosedVerifier`)
//! rejects every algorithm with `UnsupportedAlgorithm`. Real verification needs
//! an independently reviewable Ed25519 / ECDSA-P256 implementation plugged in
//! behind `SignatureVerifier` (prerequisite documented in A1_BOOT_TRUST.md).
//!
//! What IS implemented and enforced here, before any verifier is consulted:
//! strict signature-length checks, algorithm/key compatibility, key usage, key
//! trust status (revoked and untrusted keys never reach a verifier), and the
//! construction of a domain-separated signed statement that binds the image
//! digest to its format, size, identity and security version.

use super::digest::Digest;
use super::error::{BootTrustError, Result};
use super::public_key::{KeyUsage, PublicKey, TrustStatus};

/// Largest signature A1 accepts.
pub const MAX_SIGNATURE_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SignatureAlgorithm {
    /// Ed25519 (RFC 8032): 32-byte public key, 64-byte signature.
    Ed25519 = 1,
    /// ECDSA over P-256 with SHA-256: 65-byte uncompressed SEC1 key, 64-byte raw r||s.
    EcdsaP256Sha256 = 2,
}

impl SignatureAlgorithm {
    /// Strict identifier decoding; unknown ids are rejected.
    pub const fn from_id(id: u8) -> Result<Self> {
        match id {
            1 => Ok(Self::Ed25519),
            2 => Ok(Self::EcdsaP256Sha256),
            _ => Err(BootTrustError::UnsupportedAlgorithm),
        }
    }

    pub const fn id(self) -> u8 {
        self as u8
    }

    pub const fn signature_len(self) -> usize {
        match self {
            Self::Ed25519 | Self::EcdsaP256Sha256 => 64,
        }
    }

    pub const fn public_key_len(self) -> usize {
        match self {
            Self::Ed25519 => 32,
            Self::EcdsaP256Sha256 => 65,
        }
    }

    pub(super) const fn bit(self) -> u8 {
        1u8 << (self as u8 - 1)
    }
}

/// A signature of exactly the length its algorithm defines.
#[derive(Debug, Clone, Copy)]
pub struct Signature {
    alg: SignatureAlgorithm,
    bytes: [u8; MAX_SIGNATURE_LEN],
}

impl Signature {
    /// Strict construction: wrong length is a malformed signature.
    pub fn from_slice(alg: SignatureAlgorithm, data: &[u8]) -> Result<Self> {
        if data.len() != alg.signature_len() {
            return Err(BootTrustError::InvalidSignature);
        }
        let mut bytes = [0u8; MAX_SIGNATURE_LEN];
        let dst = bytes
            .get_mut(..data.len())
            .ok_or(BootTrustError::InvalidSignature)?;
        dst.copy_from_slice(data);
        Ok(Self { alg, bytes })
    }

    pub fn algorithm(&self) -> SignatureAlgorithm {
        self.alg
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.alg.signature_len()).unwrap_or(&[])
    }
}

/// Cryptographic verifier. Implementations must be real, independently
/// reviewable verifiers; returning `Ok(())` without a genuine check is a
/// security bug. `Err` means "not verified" for every reason.
pub trait SignatureVerifier {
    /// Does this verifier contain a real implementation of `alg`?
    fn supports(&self, alg: SignatureAlgorithm) -> bool;

    /// Verify `signature` over `message` with `key`. Compatibility and trust
    /// checks have already been done by `verify_signature`.
    fn verify(&self, key: &PublicKey, message: &[u8], signature: &Signature) -> Result<()>;
}

/// The production default: supports nothing, accepts nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct FailClosedVerifier;

impl SignatureVerifier for FailClosedVerifier {
    fn supports(&self, _alg: SignatureAlgorithm) -> bool {
        false
    }

    fn verify(&self, _key: &PublicKey, _message: &[u8], _signature: &Signature) -> Result<()> {
        Err(BootTrustError::UnsupportedAlgorithm)
    }
}

/// Checks algorithm/key compatibility and required usage, then asks the
/// verifier. Revoked keys and untrusted keys are rejected here, so a verifier
/// is never asked to validate against them. `trusted_only` keys must be
/// `TrustStatus::Trusted`.
pub fn verify_signature(
    verifier: &dyn SignatureVerifier,
    key: &PublicKey,
    required_usage: KeyUsage,
    signature: &Signature,
    message: &[u8],
) -> Result<()> {
    match key.status() {
        TrustStatus::Trusted => {}
        TrustStatus::Revoked => return Err(BootTrustError::RevokedKey),
        TrustStatus::Untrusted => return Err(BootTrustError::UntrustedKey),
    }
    if key.usage() != required_usage {
        return Err(BootTrustError::UntrustedKey);
    }
    if key.algorithm() != signature.algorithm() {
        return Err(BootTrustError::InvalidSignature);
    }
    if key.as_bytes().len() != key.algorithm().public_key_len()
        || signature.as_bytes().len() != signature.algorithm().signature_len()
    {
        return Err(BootTrustError::InvalidSignature);
    }
    if !verifier.supports(signature.algorithm()) {
        return Err(BootTrustError::UnsupportedAlgorithm);
    }
    verifier.verify(key, message, signature)
}

/// Fixed-capacity buffer used to assemble signed statements without allocation.
#[derive(Debug, Clone, Copy)]
pub(super) struct StatementBuf {
    buf: [u8; 192],
    len: usize,
}

impl StatementBuf {
    pub(super) const fn new() -> Self {
        Self {
            buf: [0u8; 192],
            len: 0,
        }
    }

    pub(super) fn push(&mut self, data: &[u8]) -> Result<()> {
        let end = self
            .len
            .checked_add(data.len())
            .ok_or(BootTrustError::AddressOverflow)?;
        let dst = self
            .buf
            .get_mut(self.len..end)
            .ok_or(BootTrustError::CapacityExhausted)?;
        dst.copy_from_slice(data);
        self.len = end;
        Ok(())
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        self.buf.get(..self.len).unwrap_or(&[])
    }
}

/// Domain tag for image statements; prevents a signature made for another
/// purpose (or another protocol version) from being replayed as an image signature.
pub const IMAGE_STATEMENT_DOMAIN: &[u8] = b"EXILE-GUARDIAN-A1-IMAGE-V1\0";

/// What a release signer signs for a kernel image: the measured digest plus the
/// metadata an attacker might want to alter (format, size, identity, security
/// version). Changing any field invalidates the signature.
pub(super) fn image_statement(
    format_id: u8,
    security_version: u32,
    size: u64,
    identity: &[u8],
    digest: &Digest,
) -> Result<StatementBuf> {
    let mut s = StatementBuf::new();
    s.push(IMAGE_STATEMENT_DOMAIN)?;
    s.push(&[format_id])?;
    s.push(&security_version.to_le_bytes())?;
    s.push(&size.to_le_bytes())?;
    s.push(identity)?;
    s.push(&[digest.algorithm().id()])?;
    s.push(digest.as_bytes())?;
    Ok(s)
}

/// Public so release tooling and tests can build the exact bytes to sign.
pub fn image_statement_bytes(
    format_id: u8,
    security_version: u32,
    size: u64,
    identity: &[u8],
    digest: &Digest,
    out: &mut [u8; 192],
) -> Result<usize> {
    let s = image_statement(format_id, security_version, size, identity, digest)?;
    let bytes = s.as_bytes();
    let dst = out
        .get_mut(..bytes.len())
        .ok_or(BootTrustError::CapacityExhausted)?;
    dst.copy_from_slice(bytes);
    Ok(bytes.len())
}
