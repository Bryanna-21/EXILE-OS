//! A1 verification + handoff binding into an unforgeable authorization token.
//! SPDX-License-Identifier: Apache-2.0

use crate::bootinfo::{BootInfo, MemRegion};
use crate::guardian::boot::{
    BootDecision, BootTrustError, BootTrustSession, DigestProvider, ImageDescriptor, ImageIdentity,
    KeyStore, SignatureVerifier,
};
use crate::guardian::boot::{
    MultibootHandoff, validate_bootinfo_handoff, validate_multiboot_handoff,
};
use crate::memmap_norm::Interval;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorizationError {
    Handoff(BootTrustError),
    Rejected(BootTrustError),
    RestrictedMode,
}

/// Proof that strict A1 verification and the corresponding handoff cross-check
/// both succeeded. Fields are private; callers cannot construct this token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootAuthorization {
    identity: ImageIdentity,
    load_start: u64,
    load_end: u64,
    entry: u64,
}

impl BootAuthorization {
    pub const fn identity(&self) -> ImageIdentity {
        self.identity
    }

    pub const fn load_start(&self) -> u64 {
        self.load_start
    }

    pub const fn load_end(&self) -> u64 {
        self.load_end
    }

    pub const fn entry(&self) -> u64 {
        self.entry
    }
}

fn evaluate_strict(
    session: &mut BootTrustSession,
    image: &ImageDescriptor,
    bytes: &[u8],
    keys: &KeyStore,
    digests: &dyn DigestProvider,
    verifier: &dyn SignatureVerifier,
) -> Result<(), AuthorizationError> {
    match session.evaluate(image, bytes, keys, digests, verifier) {
        BootDecision::Proceed => Ok(()),
        BootDecision::ProceedRestricted => Err(AuthorizationError::RestrictedMode),
        BootDecision::RecoveryRequired(reason) | BootDecision::Halt(reason) => {
            Err(AuthorizationError::Rejected(reason))
        }
    }
}

fn token(image: &ImageDescriptor) -> BootAuthorization {
    BootAuthorization {
        identity: *image.identity(),
        load_start: image.load_addr(),
        load_end: image.load_end(),
        entry: image.entry(),
    }
}

/// Validates the Multiboot handoff before evaluating the image. The token is
/// returned only for a strict cryptographic `Proceed`; measure-only is denied.
pub fn authorize_multiboot(
    session: &mut BootTrustSession,
    handoff: &MultibootHandoff,
    image: &ImageDescriptor,
    bytes: &[u8],
    keys: &KeyStore,
    digests: &dyn DigestProvider,
    verifier: &dyn SignatureVerifier,
) -> Result<BootAuthorization, AuthorizationError> {
    validate_multiboot_handoff(handoff, image).map_err(AuthorizationError::Handoff)?;
    evaluate_strict(session, image, bytes, keys, digests, verifier)?;
    Ok(token(image))
}

/// UEFI equivalent: validates BootInfo, region bounds and image handoff binding
/// before allowing strict A1 verification to produce an authorization token.
pub fn authorize_bootinfo(
    session: &mut BootTrustSession,
    info: &BootInfo,
    regions: &[MemRegion],
    scratch: &mut [Interval],
    image: &ImageDescriptor,
    bytes: &[u8],
    keys: &KeyStore,
    digests: &dyn DigestProvider,
    verifier: &dyn SignatureVerifier,
) -> Result<BootAuthorization, AuthorizationError> {
    validate_bootinfo_handoff(info, regions, scratch, image)
        .map_err(AuthorizationError::Handoff)?;
    evaluate_strict(session, image, bytes, keys, digests, verifier)?;
    Ok(token(image))
}
