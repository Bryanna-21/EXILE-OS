//! GUARDIAN A1 structured error type.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Every A1 operation fails closed with one of these values. Variants are plain
//! data (`Copy`, no payload that could carry key material, signatures or image
//! bytes), so an error can be logged or recorded in the measurement log without
//! leaking secrets.

use core::fmt;

/// Result alias used by every A1 module.
pub type Result<T> = core::result::Result<T, BootTrustError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootTrustError {
    /// The image descriptor is structurally invalid (zero size, oversized, bad alignment).
    InvalidImage,
    /// Load range or executable region is empty, inverted or outside the image.
    InvalidImageRange,
    /// An address or size computation exceeded `u64`.
    AddressOverflow,
    /// The entry address is not inside the executable region.
    InvalidEntryPoint,
    /// Image format is unknown or not accepted by the configuration.
    UnsupportedFormat,
    /// Digest or signature algorithm is unknown, not accepted, or has no real verifier.
    UnsupportedAlgorithm,
    /// Digest metadata is malformed (wrong length, wrong algorithm).
    InvalidDigest,
    /// The computed digest does not equal the expected digest.
    DigestMismatch,
    /// Signature metadata is malformed (wrong length, wrong algorithm, key mismatch)
    /// or the cryptographic check rejected it.
    InvalidSignature,
    /// The signing key is not in the key store.
    UnknownKey,
    /// The signing key has been revoked.
    RevokedKey,
    /// The key exists but is not trusted for the requested use.
    UntrustedKey,
    /// Required verification evidence (digest, signature or signer) is absent.
    MissingEvidence,
    /// Verification did not complete successfully.
    VerificationFailed,
    /// The requested trust-state transition is not permitted.
    InvalidTrustTransition,
    /// The boot-security configuration is contradictory or incomplete.
    InvalidBootConfig,
    /// The boot handoff is malformed or inconsistent with the verified image.
    InvalidHandoff,
    /// A fixed-capacity buffer is full.
    CapacityExhausted,
    /// A key with this identifier (or the same key material) is already enrolled.
    DuplicateKey,
    /// A trust anchor with this identifier is already registered.
    DuplicateTrustAnchor,
    /// Public-key metadata is malformed.
    InvalidKey,
    /// The trust anchor is malformed, revoked, or its provisioning is not accepted.
    InvalidTrustAnchor,
    /// Enrollment or replacement was not authorised by the trust anchor.
    Unauthorized,
    /// Image security version is below the configured minimum (rollback).
    VersionTooOld,
}

impl BootTrustError {
    /// Stable numeric code (for logs and measurement records). Never reorder.
    pub const fn code(self) -> u8 {
        match self {
            Self::InvalidImage => 1,
            Self::InvalidImageRange => 2,
            Self::AddressOverflow => 3,
            Self::InvalidEntryPoint => 4,
            Self::UnsupportedFormat => 5,
            Self::UnsupportedAlgorithm => 6,
            Self::InvalidDigest => 7,
            Self::DigestMismatch => 8,
            Self::InvalidSignature => 9,
            Self::UnknownKey => 10,
            Self::RevokedKey => 11,
            Self::UntrustedKey => 12,
            Self::MissingEvidence => 13,
            Self::VerificationFailed => 14,
            Self::InvalidTrustTransition => 15,
            Self::InvalidBootConfig => 16,
            Self::InvalidHandoff => 17,
            Self::CapacityExhausted => 18,
            Self::DuplicateKey => 19,
            Self::DuplicateTrustAnchor => 20,
            Self::InvalidKey => 21,
            Self::InvalidTrustAnchor => 22,
            Self::Unauthorized => 23,
            Self::VersionTooOld => 24,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidImage => "invalid image descriptor",
            Self::InvalidImageRange => "invalid image range",
            Self::AddressOverflow => "address arithmetic overflow",
            Self::InvalidEntryPoint => "entry point outside executable region",
            Self::UnsupportedFormat => "unsupported image format",
            Self::UnsupportedAlgorithm => "unsupported algorithm",
            Self::InvalidDigest => "invalid digest",
            Self::DigestMismatch => "digest mismatch",
            Self::InvalidSignature => "invalid signature",
            Self::UnknownKey => "unknown key",
            Self::RevokedKey => "revoked key",
            Self::UntrustedKey => "untrusted key",
            Self::MissingEvidence => "missing verification evidence",
            Self::VerificationFailed => "verification failed",
            Self::InvalidTrustTransition => "invalid trust transition",
            Self::InvalidBootConfig => "invalid boot configuration",
            Self::InvalidHandoff => "invalid boot handoff",
            Self::CapacityExhausted => "capacity exhausted",
            Self::DuplicateKey => "duplicate key",
            Self::DuplicateTrustAnchor => "duplicate trust anchor",
            Self::InvalidKey => "invalid public key",
            Self::InvalidTrustAnchor => "invalid trust anchor",
            Self::Unauthorized => "unauthorized",
            Self::VersionTooOld => "image security version below minimum",
        }
    }
}

impl fmt::Display for BootTrustError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
