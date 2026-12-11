//! A1 boot-trust enforcement policy and the boot-trust session.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Policy rules (all deterministic, none configurable into "allow"):
//!   * There is no allow-all mode and no trust-on-first-use: nothing in this
//!     module enrolls a key or accepts an unsigned image.
//!   * Strict mode (verification required): only `Verified` proceeds normally.
//!   * Measure-only mode (explicit configuration): proceeds as `Restricted`,
//!     never as `Verified`.
//!   * Every failure, including `UnsupportedAlgorithm`, rejects the image. There
//!     is deliberately no `UnsupportedAlgorithmBehavior` variant that continues.
//!   * Recovery never verifies anything and never boots the failed image as
//!     trusted: it either halts, waits for the operator (`RecoveryRequired`), or,
//!     only when configured (`AllowRestricted`) and explicitly chosen, enters
//!     `Restricted` with no trust claim.

use super::boot_config::{BootSecurityConfig, RecoveryPolicy};
use super::boot_measurement::{MeasuredResult, MeasurementEvent, MeasurementLog};
use super::digest::DigestProvider;
use super::error::{BootTrustError, Result};
use super::image::ImageDescriptor;
use super::image_verify::{VerificationOutcome, verify_image};
use super::key_store::KeyStore;
use super::signature::SignatureVerifier;
use super::trust::{TrustMachine, TrustState};

/// What to do with an algorithm that has no real implementation. One variant on
/// purpose: the answer is always "reject".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsupportedAlgorithmBehavior {
    RejectImage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnforcementMode {
    Strict,
    MeasureOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootPolicy {
    mode: EnforcementMode,
    recovery: RecoveryPolicy,
    unsupported: UnsupportedAlgorithmBehavior,
}

/// Result of applying policy to a verification outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Directive {
    Accept,
    AcceptRestricted,
    Reject { reason: BootTrustError },
}

impl BootPolicy {
    pub fn from_config(config: &BootSecurityConfig) -> Self {
        Self {
            mode: if config.verification_required() {
                EnforcementMode::Strict
            } else {
                EnforcementMode::MeasureOnly
            },
            recovery: config.recovery(),
            unsupported: UnsupportedAlgorithmBehavior::RejectImage,
        }
    }

    pub fn mode(&self) -> EnforcementMode {
        self.mode
    }

    pub fn recovery(&self) -> RecoveryPolicy {
        self.recovery
    }

    pub fn unsupported_algorithm(&self) -> UnsupportedAlgorithmBehavior {
        self.unsupported
    }

    /// Pure, deterministic decision for an outcome.
    pub fn decide(&self, outcome: VerificationOutcome) -> Directive {
        match (self.mode, outcome) {
            (EnforcementMode::Strict, VerificationOutcome::Verified) => Directive::Accept,
            (EnforcementMode::MeasureOnly, VerificationOutcome::NotVerified) => {
                Directive::AcceptRestricted
            }
            (_, VerificationOutcome::Failed(reason)) => Directive::Reject { reason },
            // Verified in measure-only mode, or NotVerified in strict mode, is
            // inconsistent: reject rather than guess.
            (_, _) => Directive::Reject {
                reason: BootTrustError::VerificationFailed,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootDecision {
    /// Image verified; boot may proceed as trusted.
    Proceed,
    /// Boot may proceed WITHOUT any trust claim (measure-only configuration).
    ProceedRestricted,
    /// Image rejected; the operator must act (new evidence, new boot attempt).
    RecoveryRequired(BootTrustError),
    /// Image rejected; stop.
    Halt(BootTrustError),
}

/// Records written by one `evaluate` call at most: transition, measurement,
/// result, rejection transition, recovery transition.
pub const RECORDS_PER_EVALUATION: usize = 5;

/// One boot-trust evaluation: owns the state machine and the measurement log.
#[derive(Debug)]
pub struct BootTrustSession {
    config: BootSecurityConfig,
    policy: BootPolicy,
    machine: TrustMachine,
    log: MeasurementLog,
}

impl BootTrustSession {
    /// The configuration is validated here; an invalid (or default/missing) one
    /// cannot start a session.
    pub fn new(config: BootSecurityConfig) -> Result<Self> {
        config.validate()?;
        Ok(Self {
            policy: BootPolicy::from_config(&config),
            config,
            machine: TrustMachine::new(),
            log: MeasurementLog::new(),
        })
    }

    pub fn state(&self) -> TrustState {
        self.machine.state()
    }

    pub fn machine(&self) -> &TrustMachine {
        &self.machine
    }

    pub fn log(&self) -> &MeasurementLog {
        &self.log
    }

    pub fn policy(&self) -> &BootPolicy {
        &self.policy
    }

    fn transition_record(&mut self, from: TrustState, to: TrustState) -> Result<()> {
        self.log
            .record(MeasurementEvent::StateTransition { from, to })
            .map(|_| ())
    }

    /// Runs verification once and applies policy. A session evaluates exactly
    /// one image; a second call is refused. Never returns a trusted decision
    /// unless the state machine reached `Verified` through a verified report.
    pub fn evaluate(
        &mut self,
        image: &ImageDescriptor,
        bytes: &[u8],
        keys: &KeyStore,
        digests: &dyn DigestProvider,
        verifier: &dyn SignatureVerifier,
    ) -> BootDecision {
        if self.machine.state() != TrustState::Uninitialized {
            return BootDecision::Halt(BootTrustError::InvalidTrustTransition);
        }
        // Make sure every record this evaluation can write will fit, so the
        // log and the state can never disagree. State stays Uninitialized
        // (never trusted) if it will not.
        if self.log.remaining() < RECORDS_PER_EVALUATION {
            return BootDecision::Halt(BootTrustError::CapacityExhausted);
        }
        if self.machine.begin_verification().is_err() {
            return BootDecision::Halt(BootTrustError::InvalidTrustTransition);
        }
        if let Err(e) =
            self.transition_record(TrustState::Uninitialized, TrustState::PendingVerification)
        {
            return self.fail_closed(e);
        }

        let report = verify_image(image, bytes, &self.config, keys, digests, verifier);

        if let Some(digest) = report.digest() {
            let event = MeasurementEvent::ImageMeasured {
                identity: *report.identity(),
                digest: *digest,
            };
            if let Err(e) = self.log.record(event) {
                return self.fail_closed(e);
            }
        }
        let result_event = MeasurementEvent::VerificationResult {
            identity: *report.identity(),
            anchor: *keys.anchor_id(),
            result: MeasuredResult::from(report.outcome()),
        };
        if let Err(e) = self.log.record(result_event) {
            return self.fail_closed(e);
        }

        match self.policy.decide(report.outcome()) {
            Directive::Accept => {
                if let Err(e) = self.machine.mark_verified(&report) {
                    return self.fail_closed(e);
                }
                if let Err(e) =
                    self.transition_record(TrustState::PendingVerification, TrustState::Verified)
                {
                    return self.demote_after_log_failure(e);
                }
                BootDecision::Proceed
            }
            Directive::AcceptRestricted => {
                if let Err(e) = self.machine.mark_restricted_unverified(&report) {
                    return self.fail_closed(e);
                }
                if let Err(e) =
                    self.transition_record(TrustState::PendingVerification, TrustState::Restricted)
                {
                    return self.demote_after_log_failure(e);
                }
                BootDecision::ProceedRestricted
            }
            Directive::Reject { reason } => self.reject(reason),
        }
    }

    fn reject(&mut self, reason: BootTrustError) -> BootDecision {
        if self.machine.reject(reason).is_err() {
            return BootDecision::Halt(reason);
        }
        // Best effort: the state, not the log, is authoritative on failure.
        let _ = self.transition_record(TrustState::PendingVerification, TrustState::Rejected);
        if self.policy.recovery() == RecoveryPolicy::Disabled {
            return BootDecision::Halt(reason);
        }
        if self.machine.require_recovery().is_err() {
            return BootDecision::Halt(reason);
        }
        let _ = self.transition_record(TrustState::Rejected, TrustState::RecoveryRequired);
        BootDecision::RecoveryRequired(reason)
    }

    /// An internal failure after evaluation started: make sure the session is
    /// not left in (or able to reach) a trusted state.
    fn fail_closed(&mut self, reason: BootTrustError) -> BootDecision {
        if self.machine.state() == TrustState::PendingVerification {
            let _ = self.machine.reject(reason);
        }
        BootDecision::Halt(reason)
    }

    /// The transition happened but could not be logged (cannot occur after the
    /// capacity pre-check). Trust is withdrawn: the caller gets `Halt`, and the
    /// state is whatever the machine allows; it is never reported as Proceed.
    fn demote_after_log_failure(&mut self, reason: BootTrustError) -> BootDecision {
        BootDecision::Halt(reason)
    }

    /// Operator's explicit choice to boot restricted after a rejection. Allowed
    /// only in `RecoveryRequired` and only when the configuration says
    /// `AllowRestricted`; recorded in the log. Grants no trust.
    pub fn choose_restricted_recovery(&mut self) -> Result<()> {
        if self.config.recovery() != RecoveryPolicy::AllowRestricted {
            return Err(BootTrustError::Unauthorized);
        }
        if self.machine.state() != TrustState::RecoveryRequired {
            return Err(BootTrustError::InvalidTrustTransition);
        }
        if self.log.remaining() < 1 {
            return Err(BootTrustError::CapacityExhausted);
        }
        self.machine.accept_restricted_recovery()?;
        self.transition_record(TrustState::RecoveryRequired, TrustState::Restricted)
    }

    /// Test-only: consume log capacity to exercise exhaustion handling.
    #[cfg(test)]
    pub(super) fn fill_log_for_test(&mut self, count: usize) {
        for _ in 0..count {
            let _ = self.transition_record(TrustState::Uninitialized, TrustState::Uninitialized);
        }
    }
}
