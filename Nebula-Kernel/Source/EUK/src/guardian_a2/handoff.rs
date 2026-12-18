//! The A1 -> A2 trust handoff.
//! SPDX-License-Identifier: Apache-2.0
//!
//! A2 never reads A1 internals beyond A1's public API. `A1Evidence` is a plain
//! summary extracted from a `BootTrustSession`; `validate_evidence` is a pure
//! function over it and is the ONLY producer of a `Grant`, which is the only
//! thing that can activate a `Monitor`.
//!
//! HONEST LIMIT: the production A1 cannot yet reach `Verified` (no signature
//! implementation, no provisioning path). The acceptance path of
//! `validate_evidence` is therefore exercised in tests on constructed
//! evidence, while real-session tests cover only the rejection paths.
//! The grant records A1's measurement-chain head; it does NOT claim that the
//! bytes in memory equal the verified image file.

use super::error::{A2Error, Result};
use super::types::Digest256;
use crate::guardian::boot::boot_measurement::{MeasuredResult, MeasurementEvent};
use crate::guardian::boot::{BootTrustSession, TrustState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantLevel {
    /// A1 reached `Verified`: regions may become Trusted.
    Verified,
    /// A1 proceeded unverified (measure-only): regions can never be Trusted.
    Restricted,
}

#[derive(Debug, Clone, Copy)]
pub struct A1Evidence {
    state: TrustState,
    chain_ok: bool,
    chain_head: [u8; 32],
    verified_result_seen: bool,
    image_digest: Option<Digest256>,
}

impl A1Evidence {
    /// Extracts evidence using only A1's public API. A verified result is
    /// accepted only when its image identity has a matching measured digest.
    pub fn from_session(session: &BootTrustSession) -> Self {
        let log = session.log();
        let mut verified_identity: Option<[u8; 32]> = None;
        let mut latest_measurement: Option<([u8; 32], Digest256)> = None;

        for record in log.iter() {
            match record.event() {
                MeasurementEvent::VerificationResult {
                    identity,
                    result: MeasuredResult::Verified,
                    ..
                } => verified_identity = Some(*identity.as_bytes()),
                MeasurementEvent::ImageMeasured { identity, digest } => {
                    let bytes = digest.as_bytes();
                    if let Ok(d) = <[u8; 32]>::try_from(bytes) {
                        latest_measurement = Some((*identity.as_bytes(), Digest256(d)));
                    }
                }
                _ => {}
            }
        }

        let (verified_result_seen, image_digest) = match session.state() {
            TrustState::Verified => match (verified_identity, latest_measurement) {
                (Some(verified), Some((measured, digest))) if verified == measured => {
                    (true, Some(digest))
                }
                _ => (false, None),
            },
            _ => (false, latest_measurement.map(|(_, digest)| digest)),
        };

        Self {
            state: session.state(),
            chain_ok: log.verify_chain(),
            chain_head: *log.chain_head(),
            verified_result_seen,
            image_digest,
        }
    }

    pub const fn state(&self) -> TrustState {
        self.state
    }

    pub const fn chain_ok(&self) -> bool {
        self.chain_ok
    }

    pub const fn chain_head(&self) -> &[u8; 32] {
        &self.chain_head
    }

    pub const fn verified_result_seen(&self) -> bool {
        self.verified_result_seen
    }

    pub const fn image_digest(&self) -> Option<&Digest256> {
        self.image_digest.as_ref()
    }

    /// Synthetic evidence is available only to the unit-test build. It cannot
    /// be called by production kernel code to manufacture a Verified grant.
    #[cfg(test)]
    pub(super) const fn for_test(
        state: TrustState,
        chain_ok: bool,
        chain_head: [u8; 32],
        verified_result_seen: bool,
        image_digest: Option<Digest256>,
    ) -> Self {
        Self {
            state,
            chain_ok,
            chain_head,
            verified_result_seen,
            image_digest,
        }
    }
}

/// Proof that A1 evidence was validated. Fields are private; only
/// `validate_evidence` constructs one.
#[derive(Debug, Clone, Copy)]
pub struct Grant {
    level: GrantLevel,
    chain_head: [u8; 32],
    image_digest: Option<Digest256>,
}

impl Grant {
    pub const fn level(&self) -> GrantLevel {
        self.level
    }

    pub const fn chain_head(&self) -> &[u8; 32] {
        &self.chain_head
    }

    pub const fn image_digest(&self) -> Option<&Digest256> {
        self.image_digest.as_ref()
    }
}

/// Pure, deterministic validation. Anything that is not clearly `Verified`
/// (or, only if `allow_restricted`, clearly `Restricted`) is refused.
pub fn validate_evidence(ev: &A1Evidence, allow_restricted: bool) -> Result<Grant> {
    if !ev.chain_ok {
        return Err(A2Error::HandoffChainBroken);
    }
    match ev.state {
        TrustState::Verified => {
            if !ev.verified_result_seen || ev.image_digest.is_none() {
                return Err(A2Error::HandoffEvidenceMissing);
            }
            Ok(Grant {
                level: GrantLevel::Verified,
                chain_head: ev.chain_head,
                image_digest: ev.image_digest,
            })
        }
        TrustState::Restricted => {
            if ev.verified_result_seen {
                // Restricted can never coexist with a verified result.
                return Err(A2Error::HandoffEvidenceMissing);
            }
            if !allow_restricted {
                return Err(A2Error::HandoffRestrictedNotAllowed);
            }
            Ok(Grant {
                level: GrantLevel::Restricted,
                chain_head: ev.chain_head,
                image_digest: ev.image_digest,
            })
        }
        TrustState::Uninitialized
        | TrustState::PendingVerification
        | TrustState::Rejected
        | TrustState::RecoveryRequired => Err(A2Error::HandoffA1NotVerified),
    }
}
