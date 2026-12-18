//! Boot-security configuration.
//! SPDX-License-Identifier: Apache-2.0
//!
//! The configuration is parsed once into an immutable `BootSecurityConfig`.
//! It fails closed:
//!   * `Default` is the strictest possible shape (verification and secure mode
//!     required) with NO accepted algorithms or formats, which `validate`
//!     rejects. A missing configuration can therefore never become permissive.
//!   * Contradictory combinations are rejected, not "resolved".
//!   * Unknown bits or identifiers are rejected, not ignored.
//!
//! `verification_required = false` is an explicit MEASURE-ONLY mode: the image
//! is digested but the boot can never reach `TrustState::Verified`; it ends in
//! `Restricted`.

use super::digest::DigestAlgorithm;
use super::error::{BootTrustError, Result};
use super::image::ImageFormat;
use super::signature::SignatureAlgorithm;

pub const FORMAT_MASK: u8 = 0b0000_0011;
pub const SIGNATURE_MASK: u8 = 0b0000_0011;
pub const DIGEST_MASK: u8 = 0b0000_0111;

/// What happens after a verification failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RecoveryPolicy {
    /// No recovery: a failed verification halts the boot.
    Disabled = 0,
    /// A failure enters `RecoveryRequired`; nothing boots until the operator
    /// supplies new evidence (a new boot attempt, a new session).
    OperatorRequired = 1,
    /// As `OperatorRequired`, and an operator may explicitly choose a
    /// `Restricted` boot. Never taken automatically; forbidden in secure mode.
    AllowRestricted = 2,
}

impl RecoveryPolicy {
    pub const fn from_id(id: u8) -> Result<Self> {
        match id {
            0 => Ok(Self::Disabled),
            1 => Ok(Self::OperatorRequired),
            2 => Ok(Self::AllowRestricted),
            _ => Err(BootTrustError::InvalidBootConfig),
        }
    }
}

/// Plain fields as delivered by a loader or configuration blob. Untrusted until
/// `BootSecurityConfig::from_raw` has validated it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawBootConfig {
    pub verification_required: bool,
    pub secure_mode_required: bool,
    pub format_mask: u8,
    pub signature_mask: u8,
    pub digest_mask: u8,
    pub recovery: u8,
    pub min_security_version: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootSecurityConfig {
    verification_required: bool,
    secure_mode_required: bool,
    formats: u8,
    signatures: u8,
    digests: u8,
    recovery: RecoveryPolicy,
    min_security_version: u32,
}

impl Default for BootSecurityConfig {
    /// Strictest shape with nothing accepted. Invalid by construction: this is
    /// what "configuration missing" looks like, and it can never verify anything.
    fn default() -> Self {
        Self {
            verification_required: true,
            secure_mode_required: true,
            formats: 0,
            signatures: 0,
            digests: 0,
            recovery: RecoveryPolicy::Disabled,
            min_security_version: 0,
        }
    }
}

impl BootSecurityConfig {
    /// Decodes and validates a raw configuration.
    pub fn from_raw(raw: &RawBootConfig) -> Result<Self> {
        let cfg = Self {
            verification_required: raw.verification_required,
            secure_mode_required: raw.secure_mode_required,
            formats: raw.format_mask,
            signatures: raw.signature_mask,
            digests: raw.digest_mask,
            recovery: RecoveryPolicy::from_id(raw.recovery)?,
            min_security_version: raw.min_security_version,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// Verification-required configuration.
    pub fn verified(
        formats: &[ImageFormat],
        signatures: &[SignatureAlgorithm],
        digests: &[DigestAlgorithm],
        recovery: RecoveryPolicy,
        secure_mode_required: bool,
        min_security_version: u32,
    ) -> Result<Self> {
        let cfg = Self {
            verification_required: true,
            secure_mode_required,
            formats: formats.iter().fold(0, |m, f| m | f.bit()),
            signatures: signatures.iter().fold(0, |m, s| m | s.bit()),
            digests: digests.iter().fold(0, |m, d| m | d.bit()),
            recovery,
            min_security_version,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// Explicit measure-only configuration (no authenticity claim is possible).
    pub fn measure_only(formats: &[ImageFormat], digests: &[DigestAlgorithm]) -> Result<Self> {
        let cfg = Self {
            verification_required: false,
            secure_mode_required: false,
            formats: formats.iter().fold(0, |m, f| m | f.bit()),
            signatures: 0,
            digests: digests.iter().fold(0, |m, d| m | d.bit()),
            recovery: RecoveryPolicy::Disabled,
            min_security_version: 0,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    /// Rejects empty or unknown acceptance sets and contradictory settings.
    pub fn validate(&self) -> Result<()> {
        if self.formats == 0 || self.formats & !FORMAT_MASK != 0 {
            return Err(BootTrustError::InvalidBootConfig);
        }
        if self.digests == 0 || self.digests & !DIGEST_MASK != 0 {
            return Err(BootTrustError::InvalidBootConfig);
        }
        if self.signatures & !SIGNATURE_MASK != 0 {
            return Err(BootTrustError::InvalidBootConfig);
        }
        if self.verification_required {
            // Verification without any accepted signature algorithm can never succeed.
            if self.signatures == 0 {
                return Err(BootTrustError::InvalidBootConfig);
            }
        } else if self.secure_mode_required
            || self.signatures != 0
            || self.recovery != RecoveryPolicy::Disabled
            || self.min_security_version != 0
        {
            // Measure-only cannot also demand secure mode, accept signatures,
            // offer recovery from a failure it cannot have, or enforce a version floor.
            return Err(BootTrustError::InvalidBootConfig);
        }
        if self.secure_mode_required && self.recovery == RecoveryPolicy::AllowRestricted {
            return Err(BootTrustError::InvalidBootConfig);
        }
        Ok(())
    }

    pub fn verification_required(&self) -> bool {
        self.verification_required
    }

    pub fn secure_mode_required(&self) -> bool {
        self.secure_mode_required
    }

    pub fn recovery(&self) -> RecoveryPolicy {
        self.recovery
    }

    pub fn min_security_version(&self) -> u32 {
        self.min_security_version
    }

    pub fn accepts_format(&self, f: ImageFormat) -> bool {
        self.formats & f.bit() != 0
    }

    pub fn accepts_signature(&self, a: SignatureAlgorithm) -> bool {
        self.signatures & a.bit() != 0
    }

    pub fn accepts_digest(&self, a: DigestAlgorithm) -> bool {
        self.digests & a.bit() != 0
    }
}
