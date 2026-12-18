//! Bounded kernel-image descriptor.
//! SPDX-License-Identifier: Apache-2.0
//!
//! A descriptor is pure data about an image: format, size, load range, executable
//! region, entry address, identity and the verification evidence that travels with
//! it. This module never dereferences an address; every address and size is
//! combined with checked arithmetic and the descriptor can only be built through
//! `ImageDescriptor::new`, which validates it. Fields are private, so a
//! descriptor that passed validation cannot be edited into an invalid one.
//!
//! The evidence inside `VerificationMetadata` is UNTRUSTED INPUT until
//! `image_verify` has checked it against a trusted key.

use super::digest::Digest;
use super::error::{BootTrustError, Result};
use super::public_key::KeyId;
use super::signature::Signature;
use super::validation::{
    PAGE_SIZE, range_within, validate_alignment, validate_entry_point, validate_range,
    validate_size,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ImageFormat {
    /// ELF64 kernel image (the existing EUK Multiboot/UEFI kernel ELF).
    Elf64 = 1,
    /// Flat binary image.
    FlatBinary = 2,
}

impl ImageFormat {
    /// Strict identifier decoding; unknown formats are rejected.
    pub const fn from_id(id: u8) -> Result<Self> {
        match id {
            1 => Ok(Self::Elf64),
            2 => Ok(Self::FlatBinary),
            _ => Err(BootTrustError::UnsupportedFormat),
        }
    }

    pub const fn id(self) -> u8 {
        self as u8
    }

    pub(super) const fn bit(self) -> u8 {
        1u8 << (self as u8 - 1)
    }
}

pub const IDENTITY_LEN: usize = 32;

/// Opaque 32-byte release identity (for example a release-manifest hash). It is
/// covered by the signature, so it cannot be altered without detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageIdentity([u8; IDENTITY_LEN]);

impl ImageIdentity {
    pub const fn new(bytes: [u8; IDENTITY_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; IDENTITY_LEN] {
        &self.0
    }
}

/// Evidence delivered with an image. Every part is optional here; whether a
/// missing part is acceptable is decided by `BootSecurityConfig` (when
/// verification is required, any missing part fails verification).
#[derive(Debug, Clone, Copy, Default)]
pub struct VerificationMetadata {
    expected_digest: Option<Digest>,
    signature: Option<Signature>,
    signer: Option<KeyId>,
    security_version: u32,
}

impl VerificationMetadata {
    pub const fn new() -> Self {
        Self {
            expected_digest: None,
            signature: None,
            signer: None,
            security_version: 0,
        }
    }

    pub fn with_digest(mut self, digest: Digest) -> Self {
        self.expected_digest = Some(digest);
        self
    }

    pub fn with_signature(mut self, signature: Signature, signer: KeyId) -> Self {
        self.signature = Some(signature);
        self.signer = Some(signer);
        self
    }

    pub fn with_security_version(mut self, version: u32) -> Self {
        self.security_version = version;
        self
    }

    pub fn expected_digest(&self) -> Option<&Digest> {
        self.expected_digest.as_ref()
    }

    pub fn signature(&self) -> Option<&Signature> {
        self.signature.as_ref()
    }

    pub fn signer(&self) -> Option<&KeyId> {
        self.signer.as_ref()
    }

    pub fn security_version(&self) -> u32 {
        self.security_version
    }
}

/// Raw, not-yet-validated description of an image (what a loader would report).
#[derive(Debug, Clone, Copy)]
pub struct ImageParams {
    pub format: ImageFormat,
    pub size: u64,
    pub load_addr: u64,
    pub entry_addr: u64,
    pub exec_start: u64,
    pub exec_size: u64,
    pub identity: ImageIdentity,
}

#[derive(Debug, Clone, Copy)]
pub struct ImageDescriptor {
    format: ImageFormat,
    size: u64,
    load_addr: u64,
    load_end: u64,
    entry_addr: u64,
    exec_start: u64,
    exec_end: u64,
    identity: ImageIdentity,
    metadata: VerificationMetadata,
}

impl ImageDescriptor {
    /// Validates `params` and builds a descriptor. Rejects: size 0 or above the
    /// A1 maximum, a load address that is not page aligned, any address overflow,
    /// an empty executable region, an executable region outside the image, and an
    /// entry address outside the executable region.
    pub fn new(params: ImageParams, metadata: VerificationMetadata) -> Result<Self> {
        validate_size(params.size)?;
        validate_alignment(params.load_addr, PAGE_SIZE)?;
        let (_, load_end) = validate_range(params.load_addr, params.size)?;
        let (_, exec_end) = validate_range(params.exec_start, params.exec_size)?;
        let desc = Self {
            format: params.format,
            size: params.size,
            load_addr: params.load_addr,
            load_end,
            entry_addr: params.entry_addr,
            exec_start: params.exec_start,
            exec_end,
            identity: params.identity,
            metadata,
        };
        desc.revalidate()?;
        Ok(desc)
    }

    /// Re-checks every invariant. Cheap; called again by the verification
    /// pipeline so a descriptor is never trusted merely because it exists.
    pub fn revalidate(&self) -> Result<()> {
        validate_size(self.size)?;
        validate_alignment(self.load_addr, PAGE_SIZE)?;
        let (load_start, load_end) = validate_range(self.load_addr, self.size)?;
        if load_end != self.load_end {
            return Err(BootTrustError::InvalidImage);
        }
        if self.exec_start >= self.exec_end {
            return Err(BootTrustError::InvalidImageRange);
        }
        if !range_within((self.exec_start, self.exec_end), (load_start, load_end)) {
            return Err(BootTrustError::InvalidImageRange);
        }
        validate_entry_point(self.entry_addr, self.exec_start, self.exec_end)
    }

    pub fn format(&self) -> ImageFormat {
        self.format
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn load_addr(&self) -> u64 {
        self.load_addr
    }

    /// Exclusive end of the load range.
    pub fn load_end(&self) -> u64 {
        self.load_end
    }

    pub fn entry(&self) -> u64 {
        self.entry_addr
    }

    pub fn exec_start(&self) -> u64 {
        self.exec_start
    }

    /// Exclusive end of the executable region.
    pub fn exec_end(&self) -> u64 {
        self.exec_end
    }

    pub fn identity(&self) -> &ImageIdentity {
        &self.identity
    }

    pub fn metadata(&self) -> &VerificationMetadata {
        &self.metadata
    }
}
