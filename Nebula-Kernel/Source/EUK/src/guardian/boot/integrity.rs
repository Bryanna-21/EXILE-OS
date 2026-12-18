//! Image-integrity validation (measurement and comparison only).
//! SPDX-License-Identifier: Apache-2.0
//!
//! These routines operate on a byte slice the caller has ALREADY obtained; they
//! never load an image and never dereference a physical address. Producing that
//! slice safely (mapping, copying, bounds) is the loader's job, which keeps
//! verification separate from loading.
//!
//! Integrity is not authenticity: matching an expected digest shows the bytes
//! equal what the (possibly attacker-supplied) metadata names. `image_verify`
//! adds the signature check that gives the digest meaning.
//!
//! This is boot-time validation of one image. It is NOT runtime kernel integrity
//! monitoring; that belongs to later GUARDIAN milestones.

use super::boot_config::BootSecurityConfig;
use super::digest::{Digest, DigestAlgorithm, DigestProvider};
use super::error::{BootTrustError, Result};
use super::image::ImageDescriptor;
use super::validation::validate_digest_metadata;

/// The descriptor must be internally consistent and describe exactly the bytes supplied.
pub fn check_descriptor(desc: &ImageDescriptor, image: &[u8]) -> Result<()> {
    desc.revalidate()?;
    let len = u64::try_from(image.len()).map_err(|_| BootTrustError::AddressOverflow)?;
    if len != desc.size() {
        return Err(BootTrustError::InvalidImage);
    }
    Ok(())
}

/// Expected-digest metadata must be well formed and use an accepted algorithm.
pub fn check_expected_digest(expected: &Digest, config: &BootSecurityConfig) -> Result<()> {
    validate_digest_metadata(expected.algorithm(), expected.as_bytes().len())?;
    if !config.accepts_digest(expected.algorithm()) {
        return Err(BootTrustError::UnsupportedAlgorithm);
    }
    Ok(())
}

/// Computes the digest of `image`; an algorithm the provider cannot really
/// compute is `UnsupportedAlgorithm`, never a substitute.
pub fn measure(
    image: &[u8],
    alg: DigestAlgorithm,
    provider: &dyn DigestProvider,
) -> Result<Digest> {
    if !provider.supports(alg) {
        return Err(BootTrustError::UnsupportedAlgorithm);
    }
    provider.compute(alg, image)
}

/// Recomputes the digest and compares it, in constant time, with the expected
/// value. Changed contents produce `DigestMismatch`.
pub fn verify_digest(
    image: &[u8],
    expected: &Digest,
    provider: &dyn DigestProvider,
) -> Result<Digest> {
    let computed = measure(image, expected.algorithm(), provider)?;
    if !computed.ct_eq(expected) {
        return Err(BootTrustError::DigestMismatch);
    }
    Ok(computed)
}
