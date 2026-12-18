//! Boot trust state machine.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Valid transitions (everything else is `InvalidTrustTransition`):
//!
//!   Uninitialized      -> PendingVerification
//!   PendingVerification-> Verified | Rejected | Restricted
//!   Rejected           -> RecoveryRequired
//!   RecoveryRequired   -> Restricted
//!
//! `Verified`, `Restricted` are terminal. A `Rejected` boot can never become
//! `Verified`; recovery from rejection means a NEW boot attempt (a new machine)
//! with new evidence. The state field is private and the transition methods are
//! the only mutators, so state cannot be assigned arbitrarily. `Verified` can
//! only be reached by presenting a `VerificationReport` that is itself verified
//! (reports cannot be fabricated outside `image_verify`).

use super::error::{BootTrustError, Result};
use super::image_verify::{VerificationOutcome, VerificationReport};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TrustState {
    Uninitialized = 0,
    PendingVerification = 1,
    Verified = 2,
    Rejected = 3,
    Restricted = 4,
    RecoveryRequired = 5,
}

impl TrustState {
    pub const ALL: [TrustState; 6] = [
        TrustState::Uninitialized,
        TrustState::PendingVerification,
        TrustState::Verified,
        TrustState::Rejected,
        TrustState::Restricted,
        TrustState::RecoveryRequired,
    ];

    pub const fn id(self) -> u8 {
        self as u8
    }
}

/// The complete transition table.
pub const fn is_valid_transition(from: TrustState, to: TrustState) -> bool {
    matches!(
        (from, to),
        (TrustState::Uninitialized, TrustState::PendingVerification)
            | (TrustState::PendingVerification, TrustState::Verified)
            | (TrustState::PendingVerification, TrustState::Rejected)
            | (TrustState::PendingVerification, TrustState::Restricted)
            | (TrustState::Rejected, TrustState::RecoveryRequired)
            | (TrustState::RecoveryRequired, TrustState::Restricted)
    )
}

#[derive(Debug, Clone, Copy)]
pub struct TrustMachine {
    state: TrustState,
    rejection: Option<BootTrustError>,
}

impl Default for TrustMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl TrustMachine {
    pub const fn new() -> Self {
        Self {
            state: TrustState::Uninitialized,
            rejection: None,
        }
    }

    pub fn state(&self) -> TrustState {
        self.state
    }

    /// Why the image was rejected, if it was.
    pub fn rejection(&self) -> Option<BootTrustError> {
        self.rejection
    }

    pub fn is_verified(&self) -> bool {
        self.state == TrustState::Verified
    }

    fn step(&mut self, to: TrustState) -> Result<()> {
        if !is_valid_transition(self.state, to) {
            return Err(BootTrustError::InvalidTrustTransition);
        }
        self.state = to;
        Ok(())
    }

    pub fn begin_verification(&mut self) -> Result<()> {
        self.step(TrustState::PendingVerification)
    }

    /// Requires evidence: a report whose outcome is `Verified` with every stage
    /// complete. Anything else leaves the state unchanged.
    pub fn mark_verified(&mut self, report: &VerificationReport) -> Result<()> {
        if self.state != TrustState::PendingVerification {
            return Err(BootTrustError::InvalidTrustTransition);
        }
        if !report.is_verified() {
            return Err(BootTrustError::MissingEvidence);
        }
        self.step(TrustState::Verified)
    }

    /// Measure-only boots: allowed only with a `NotVerified` report.
    pub fn mark_restricted_unverified(&mut self, report: &VerificationReport) -> Result<()> {
        if self.state != TrustState::PendingVerification {
            return Err(BootTrustError::InvalidTrustTransition);
        }
        if report.outcome() != VerificationOutcome::NotVerified {
            return Err(BootTrustError::MissingEvidence);
        }
        self.step(TrustState::Restricted)
    }

    pub fn reject(&mut self, reason: BootTrustError) -> Result<()> {
        self.step(TrustState::Rejected)?;
        self.rejection = Some(reason);
        Ok(())
    }

    pub fn require_recovery(&mut self) -> Result<()> {
        self.step(TrustState::RecoveryRequired)
    }

    /// Explicit operator choice, gated by `RecoveryPolicy::AllowRestricted`
    /// in the session layer.
    pub fn accept_restricted_recovery(&mut self) -> Result<()> {
        self.step(TrustState::Restricted)
    }
}
