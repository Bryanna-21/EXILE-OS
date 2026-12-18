//! Image-verification orchestration.
//! SPDX-License-Identifier: Apache-2.0
//!
//! `verify_image` runs the whole chain and returns a structured report:
//!
//!   1. configuration valid              (STAGE_CONFIG)
//!   2. descriptor valid + matches bytes (STAGE_DESCRIPTOR)
//!   3. format accepted                  (STAGE_FORMAT)
//!   4. evidence present, version floor  -
//!   5. digest recomputed and equal      (STAGE_DIGEST)
//!   6. signature valid under a TRUSTED, non-revoked key (STAGE_SIGNATURE)
//!
//! `VerificationOutcome::Verified` is only produced when every stage bit is set;
//! any early exit yields `Failed(reason)` with the stages that did complete, so a
//! partial verification can never be reported as success. Reports have private
//! fields and no public constructor: a caller cannot fabricate a verified report.
//!
//! With the production `FailClosedVerifier` (the only signature verifier A1
//! ships) step 6 always ends in `Failed(UnsupportedAlgorithm)`.

use super::boot_config::BootSecurityConfig;
use super::digest::{Digest, DigestAlgorithm, DigestProvider};
use super::error::{BootTrustError, Result};
use super::image::{ImageDescriptor, ImageIdentity};
use super::integrity;
use super::key_store::KeyStore;
use super::public_key::{KeyId, KeyUsage};
use super::signature::{SignatureVerifier, image_statement, verify_signature};

pub const STAGE_CONFIG: u8 = 1 << 0;
pub const STAGE_DESCRIPTOR: u8 = 1 << 1;
pub const STAGE_FORMAT: u8 = 1 << 2;
pub const STAGE_DIGEST: u8 = 1 << 3;
pub const STAGE_SIGNATURE: u8 = 1 << 4;
pub const ALL_STAGES: u8 =
    STAGE_CONFIG | STAGE_DESCRIPTOR | STAGE_FORMAT | STAGE_DIGEST | STAGE_SIGNATURE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationOutcome {
    /// Every stage passed, including a signature from a trusted key.
    Verified,
    /// Only possible when the configuration does not require verification
    /// (measure-only). Authenticity was NOT established.
    NotVerified,
    Failed(BootTrustError),
}

#[derive(Debug, Clone, Copy)]
pub struct VerificationReport {
    outcome: VerificationOutcome,
    stages: u8,
    digest: Option<Digest>,
    signer: Option<KeyId>,
    identity: ImageIdentity,
}

impl VerificationReport {
    fn start(identity: ImageIdentity) -> Self {
        // Starts as a failure: success must be earned, never defaulted.
        Self {
            outcome: VerificationOutcome::Failed(BootTrustError::VerificationFailed),
            stages: 0,
            digest: None,
            signer: None,
            identity,
        }
    }

    pub fn outcome(&self) -> VerificationOutcome {
        self.outcome
    }

    pub fn is_verified(&self) -> bool {
        self.outcome == VerificationOutcome::Verified && self.stages == ALL_STAGES
    }

    /// Bit set of the stages that completed successfully.
    pub fn stages_completed(&self) -> u8 {
        self.stages
    }

    /// The digest computed from the image, when one was computed (also set on a
    /// mismatch). A measurement, not proof of authenticity.
    pub fn digest(&self) -> Option<&Digest> {
        self.digest.as_ref()
    }

    pub fn signer(&self) -> Option<&KeyId> {
        self.signer.as_ref()
    }

    pub fn identity(&self) -> &ImageIdentity {
        &self.identity
    }
}

/// Verifies `image` (the bytes the descriptor describes) end to end.
pub fn verify_image(
    desc: &ImageDescriptor,
    image: &[u8],
    config: &BootSecurityConfig,
    keys: &KeyStore,
    digests: &dyn DigestProvider,
    verifier: &dyn SignatureVerifier,
) -> VerificationReport {
    let mut report = VerificationReport::start(*desc.identity());
    report.outcome = match run(&mut report, desc, image, config, keys, digests, verifier) {
        Ok(outcome) => outcome,
        Err(e) => VerificationOutcome::Failed(e),
    };
    // Defence in depth: a Verified outcome with missing stages is downgraded.
    if report.outcome == VerificationOutcome::Verified && report.stages != ALL_STAGES {
        report.outcome = VerificationOutcome::Failed(BootTrustError::VerificationFailed);
    }
    report
}

fn run(
    report: &mut VerificationReport,
    desc: &ImageDescriptor,
    image: &[u8],
    config: &BootSecurityConfig,
    keys: &KeyStore,
    digests: &dyn DigestProvider,
    verifier: &dyn SignatureVerifier,
) -> Result<VerificationOutcome> {
    config.validate()?;
    report.stages |= STAGE_CONFIG;

    integrity::check_descriptor(desc, image)?;
    report.stages |= STAGE_DESCRIPTOR;

    if !config.accepts_format(desc.format()) {
        return Err(BootTrustError::UnsupportedFormat);
    }
    report.stages |= STAGE_FORMAT;

    if !config.verification_required() {
        return measure_only(report, image, config, digests);
    }

    let meta = desc.metadata();
    let expected = meta
        .expected_digest()
        .ok_or(BootTrustError::MissingEvidence)?;
    let signature = meta.signature().ok_or(BootTrustError::MissingEvidence)?;
    let signer = meta.signer().ok_or(BootTrustError::MissingEvidence)?;
    report.signer = Some(*signer);

    if meta.security_version() < config.min_security_version() {
        return Err(BootTrustError::VersionTooOld);
    }

    // Digest: recompute from the bytes and compare in constant time.
    integrity::check_expected_digest(expected, config)?;
    let computed = integrity::measure(image, expected.algorithm(), digests)?;
    report.digest = Some(computed);
    if !computed.ct_eq(expected) {
        return Err(BootTrustError::DigestMismatch);
    }
    report.stages |= STAGE_DIGEST;

    // Signature: only a trusted, non-revoked image-signing key is ever consulted.
    if !config.accepts_signature(signature.algorithm()) {
        return Err(BootTrustError::UnsupportedAlgorithm);
    }
    let key = keys.lookup_trusted(signer)?;
    let statement = image_statement(
        desc.format().id(),
        meta.security_version(),
        desc.size(),
        desc.identity().as_bytes(),
        &computed,
    )?;
    verify_signature(
        verifier,
        key,
        KeyUsage::ImageSigning,
        signature,
        statement.as_bytes(),
    )?;
    report.stages |= STAGE_SIGNATURE;

    if report.stages != ALL_STAGES {
        return Err(BootTrustError::VerificationFailed);
    }
    Ok(VerificationOutcome::Verified)
}

/// Measure-only: digest the image with the first accepted, implemented
/// algorithm. Never yields `Verified`.
fn measure_only(
    report: &mut VerificationReport,
    image: &[u8],
    config: &BootSecurityConfig,
    digests: &dyn DigestProvider,
) -> Result<VerificationOutcome> {
    const ORDER: [DigestAlgorithm; 3] = [
        DigestAlgorithm::Sha256,
        DigestAlgorithm::Sha384,
        DigestAlgorithm::Sha512,
    ];
    let alg = ORDER
        .iter()
        .copied()
        .find(|a| config.accepts_digest(*a) && digests.supports(*a))
        .ok_or(BootTrustError::UnsupportedAlgorithm)?;
    report.digest = Some(integrity::measure(image, alg, digests)?);
    report.stages |= STAGE_DIGEST;
    Ok(VerificationOutcome::NotVerified)
}
