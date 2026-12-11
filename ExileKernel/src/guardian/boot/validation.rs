//! Shared A1 validation routines. Checked arithmetic only.
//! SPDX-License-Identifier: Apache-2.0
//!
//! No function here dereferences an address: addresses are plain `u64` values
//! that are compared and combined with `checked_*` operations. Overflow is an
//! error, never a wrapped value.

use super::boot_config::BootSecurityConfig;
use super::digest::DigestAlgorithm;
use super::error::{BootTrustError, Result};
use super::public_key::KeyId;
use super::signature::SignatureAlgorithm;

/// Page size assumed for image and kernel-range alignment (matches `range::PAGE_SIZE`).
pub const PAGE_SIZE: u64 = 4096;
/// Largest kernel image A1 will describe (256 MiB).
pub const MAX_IMAGE_SIZE: u64 = 256 * 1024 * 1024;

/// Returns `(start, end)` of the half-open range `[start, start + size)`.
/// Rejects empty ranges and overflow.
pub fn validate_range(start: u64, size: u64) -> Result<(u64, u64)> {
    if size == 0 {
        return Err(BootTrustError::InvalidImageRange);
    }
    let end = start
        .checked_add(size)
        .ok_or(BootTrustError::AddressOverflow)?;
    Ok((start, end))
}

/// Image size must be non-zero and at most `MAX_IMAGE_SIZE`.
pub fn validate_size(size: u64) -> Result<()> {
    if size == 0 || size > MAX_IMAGE_SIZE {
        return Err(BootTrustError::InvalidImage);
    }
    Ok(())
}

/// `align` must be a power of two; `addr` must be a multiple of it.
pub fn validate_alignment(addr: u64, align: u64) -> Result<()> {
    if align == 0 || !align.is_power_of_two() {
        return Err(BootTrustError::InvalidImage);
    }
    // align is a power of two, so align - 1 cannot underflow (align >= 1).
    let mask = align.checked_sub(1).ok_or(BootTrustError::InvalidImage)?;
    if addr & mask != 0 {
        return Err(BootTrustError::InvalidImage);
    }
    Ok(())
}

/// `inner` must lie fully inside `outer`; both are half-open `(start, end)` pairs.
pub fn range_within(inner: (u64, u64), outer: (u64, u64)) -> bool {
    inner.0 >= outer.0 && inner.1 <= outer.1 && inner.0 < inner.1 && outer.0 < outer.1
}

/// Do two non-empty half-open ranges intersect?
pub fn ranges_overlap(a: (u64, u64), b: (u64, u64)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// The entry address must be inside the executable region `[exec_start, exec_end)`.
pub fn validate_entry_point(entry: u64, exec_start: u64, exec_end: u64) -> Result<()> {
    if exec_start >= exec_end {
        return Err(BootTrustError::InvalidImageRange);
    }
    if entry < exec_start || entry >= exec_end {
        return Err(BootTrustError::InvalidEntryPoint);
    }
    Ok(())
}

/// Digest metadata: the algorithm must be implemented and the length exact.
pub fn validate_digest_metadata(alg: DigestAlgorithm, len: usize) -> Result<()> {
    if len != alg.digest_len() {
        return Err(BootTrustError::InvalidDigest);
    }
    Ok(())
}

/// Signature metadata: the length must be exactly what the algorithm defines.
pub fn validate_signature_metadata(alg: SignatureAlgorithm, len: usize) -> Result<()> {
    if len != alg.signature_len() {
        return Err(BootTrustError::InvalidSignature);
    }
    Ok(())
}

/// Key identifiers must not be all-zero (the all-zero value is "no key").
pub fn validate_key_id(id: &KeyId) -> Result<()> {
    if id.as_bytes().iter().all(|b| *b == 0) {
        return Err(BootTrustError::InvalidKey);
    }
    Ok(())
}

/// Configuration validation (delegates to the config's own contradiction checks).
pub fn validate_config(config: &BootSecurityConfig) -> Result<()> {
    config.validate()
}
