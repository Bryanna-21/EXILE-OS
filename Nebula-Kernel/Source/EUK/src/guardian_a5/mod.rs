//! GUARDIAN A5 — boot attack protection policy.
//! SPDX-License-Identifier: Apache-2.0
//!
//! Bounded, allocation-free policy evaluation for authenticated boot evidence.
//! This module is deliberately dormant: platform adapters must obtain evidence
//! from trusted A1-A4/platform implementations before constructing a snapshot.
//! It does not read firmware, flash, NVRAM, TPMs, or hardware itself.
#![allow(dead_code)]

use crate::guardian::boot::boot_measurement::{MeasuredResult, MeasurementEvent};
use crate::guardian::boot::{BootTrustSession, TrustState};
use crate::guardian_a3::authorization::BootAuthorization;
use crate::guardian_a4::{EarlyBoot, InitState};

pub const MAX_COMPONENTS: usize = 8;
pub const DIGEST_SIZE: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ComponentKind {
    Bootloader = 1,
    Kernel = 2,
    Initramfs = 3,
    EarlyDriver = 4,
    BootConfiguration = 5,
    RecoveryImage = 6,
    Other = 255,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComponentEvidence {
    pub kind: ComponentKind,
    pub expected_digest: [u8; DIGEST_SIZE],
    pub measured_digest: [u8; DIGEST_SIZE],
    pub authorized: bool,
    pub measured: bool,
}

impl ComponentEvidence {
    pub const fn new(
        kind: ComponentKind,
        expected_digest: [u8; DIGEST_SIZE],
        measured_digest: [u8; DIGEST_SIZE],
        authorized: bool,
        measured: bool,
    ) -> Self {
        Self {
            kind,
            expected_digest,
            measured_digest,
            authorized,
            measured,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootEvidence {
    // Private: these flags are derived from the real A1/A3/A4 objects.
    a1_verified: bool,
    a3_authorized: bool,
    a4_active: bool,
    /// Authenticated firmware/boot-chain baseline; not a caller's guess.
    pub firmware_baseline_verified: bool,
    /// Boot configuration was authenticated against its expected digest.
    pub boot_configuration_authenticated: bool,
    /// A durable platform rollback-floor backend validated the image version.
    pub rollback_floor_valid: bool,
    /// Explicit recovery image authorization from the trusted boot authority.
    pub recovery_image_authorized: bool,
    /// Recovery was requested through an authenticated control path.
    pub recovery_requested: bool,
    pub component_count: usize,
    pub components: [Option<ComponentEvidence>; MAX_COMPONENTS],
}

impl BootEvidence {
    pub const fn empty() -> Self {
        Self {
            a1_verified: false,
            a3_authorized: false,
            a4_active: false,
            firmware_baseline_verified: false,
            boot_configuration_authenticated: false,
            rollback_floor_valid: false,
            recovery_image_authorized: false,
            recovery_requested: false,
            component_count: 0,
            components: [None; MAX_COMPONENTS],
        }
    }

    pub const fn a1_verified(&self) -> bool {
        self.a1_verified
    }

    pub const fn a3_authorized(&self) -> bool {
        self.a3_authorized
    }

    pub const fn a4_active(&self) -> bool {
        self.a4_active
    }

    /// Bind this snapshot to A1's session, A3's token and A4's state.
    /// Clear flags first so every refused binding remains fail-closed.
    pub fn bind_trust_chain(
        &mut self,
        authorization: &BootAuthorization,
        session: &BootTrustSession,
        early_boot: &EarlyBoot,
    ) -> Result<(), FailureReason> {
        self.a1_verified = false;
        self.a3_authorized = false;
        self.a4_active = false;
        let mut facts = ChainFacts {
            a4_active: early_boot.state() == InitState::Active,
            session_verified: session.state() == TrustState::Verified,
            chain_intact: session.log().verify_chain(),
            verified_for_image: false,
            measured_for_image: false,
            contradicted: false,
        };
        for record in session.log().iter() {
            match record.event() {
                MeasurementEvent::VerificationResult {
                    identity, result, ..
                } if *identity == authorization.identity() => {
                    if *result == MeasuredResult::Verified {
                        facts.verified_for_image = true;
                    } else {
                        facts.contradicted = true;
                    }
                }
                MeasurementEvent::ImageMeasured { identity, .. }
                    if *identity == authorization.identity() =>
                {
                    facts.measured_for_image = true;
                }
                _ => {}
            }
        }
        judge_chain(&facts)?;
        self.a1_verified = true;
        self.a3_authorized = true;
        self.a4_active = true;
        Ok(())
    }

    pub fn push_component(&mut self, component: ComponentEvidence) -> Result<(), FailureReason> {
        if self.component_count >= MAX_COMPONENTS {
            return Err(FailureReason::ComponentCapacityExceeded);
        }
        let slot = self
            .components
            .get_mut(self.component_count)
            .ok_or(FailureReason::ComponentCapacityExceeded)?;
        *slot = Some(component);
        self.component_count = self
            .component_count
            .checked_add(1)
            .ok_or(FailureReason::ComponentCapacityExceeded)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChainFacts {
    a4_active: bool,
    session_verified: bool,
    chain_intact: bool,
    verified_for_image: bool,
    measured_for_image: bool,
    contradicted: bool,
}

fn judge_chain(facts: &ChainFacts) -> Result<(), FailureReason> {
    if !facts.a4_active {
        return Err(FailureReason::A4NotActive);
    }
    if !facts.session_verified || !facts.chain_intact || facts.contradicted {
        return Err(FailureReason::A1NotVerified);
    }
    if !facts.verified_for_image || !facts.measured_for_image {
        return Err(FailureReason::A3NotAuthorized);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FailureReason {
    A1NotVerified = 1,
    A3NotAuthorized = 2,
    A4NotActive = 3,
    FirmwareBaselineUnverified = 4,
    BootConfigurationUnauthenticated = 5,
    RollbackFloorInvalid = 6,
    ComponentCapacityExceeded = 7,
    ComponentMissing = 8,
    ComponentNotMeasured = 9,
    ComponentNotAuthorized = 10,
    ComponentDigestMismatch = 11,
    DuplicateComponent = 12,
    RecoveryNotAuthorized = 13,
    RecoveryNotRequested = 14,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootDecision {
    PermitNormalBoot,
    PermitRestrictedRecovery,
    Deny(FailureReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootProtection;

impl BootProtection {
    /// Evaluate only a complete bounded evidence snapshot. Any missing or
    /// inconsistent evidence denies normal boot. Recovery is a separate,
    /// explicitly authorized restricted decision; it is never an implicit
    /// fallback after verification failure.
    pub fn evaluate(evidence: &BootEvidence) -> BootDecision {
        if evidence.component_count > MAX_COMPONENTS {
            return BootDecision::Deny(FailureReason::ComponentCapacityExceeded);
        }

        if evidence.recovery_requested {
            if !evidence.recovery_image_authorized {
                return BootDecision::Deny(FailureReason::RecoveryNotAuthorized);
            }
            if !evidence.firmware_baseline_verified {
                return BootDecision::Deny(FailureReason::FirmwareBaselineUnverified);
            }
            if !evidence.boot_configuration_authenticated {
                return BootDecision::Deny(FailureReason::BootConfigurationUnauthenticated);
            }
            if !evidence.rollback_floor_valid {
                return BootDecision::Deny(FailureReason::RollbackFloorInvalid);
            }
            return match Self::validate_components(evidence, &[ComponentKind::RecoveryImage]) {
                Ok(()) => BootDecision::PermitRestrictedRecovery,
                Err(reason) => BootDecision::Deny(reason),
            };
        }

        if !evidence.a1_verified {
            return BootDecision::Deny(FailureReason::A1NotVerified);
        }
        if !evidence.a3_authorized {
            return BootDecision::Deny(FailureReason::A3NotAuthorized);
        }
        if !evidence.a4_active {
            return BootDecision::Deny(FailureReason::A4NotActive);
        }
        if !evidence.firmware_baseline_verified {
            return BootDecision::Deny(FailureReason::FirmwareBaselineUnverified);
        }
        if !evidence.boot_configuration_authenticated {
            return BootDecision::Deny(FailureReason::BootConfigurationUnauthenticated);
        }
        if !evidence.rollback_floor_valid {
            return BootDecision::Deny(FailureReason::RollbackFloorInvalid);
        }
        match Self::validate_components(
            evidence,
            &[ComponentKind::Bootloader, ComponentKind::Kernel],
        ) {
            Ok(()) => BootDecision::PermitNormalBoot,
            Err(reason) => BootDecision::Deny(reason),
        }
    }

    fn validate_components(
        evidence: &BootEvidence,
        required: &[ComponentKind],
    ) -> Result<(), FailureReason> {
        if evidence.component_count == 0 {
            return Err(FailureReason::ComponentMissing);
        }
        for index in 0..evidence.component_count {
            let current = evidence
                .components
                .get(index)
                .and_then(Option::as_ref)
                .ok_or(FailureReason::ComponentMissing)?;
            if !current.measured {
                return Err(FailureReason::ComponentNotMeasured);
            }
            if !current.authorized {
                return Err(FailureReason::ComponentNotAuthorized);
            }
            if current.expected_digest == [0; DIGEST_SIZE]
                || current.measured_digest == [0; DIGEST_SIZE]
                || current.expected_digest != current.measured_digest
            {
                return Err(FailureReason::ComponentDigestMismatch);
            }
            for prior_index in 0..index {
                let prior = evidence
                    .components
                    .get(prior_index)
                    .and_then(Option::as_ref)
                    .ok_or(FailureReason::ComponentMissing)?;
                if prior.kind == current.kind {
                    return Err(FailureReason::DuplicateComponent);
                }
            }
        }
        for required_kind in required {
            let found = evidence.components[..evidence.component_count]
                .iter()
                .flatten()
                .any(|component| component.kind == *required_kind);
            if !found {
                return Err(FailureReason::ComponentMissing);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_evidence() -> BootEvidence {
        let mut evidence = BootEvidence::empty();
        evidence.a1_verified = true;
        evidence.a3_authorized = true;
        evidence.a4_active = true;
        evidence.firmware_baseline_verified = true;
        evidence.boot_configuration_authenticated = true;
        evidence.rollback_floor_valid = true;
        let digest = [0x5A; DIGEST_SIZE];
        let bootloader =
            ComponentEvidence::new(ComponentKind::Bootloader, digest, digest, true, true);
        let kernel = ComponentEvidence::new(ComponentKind::Kernel, digest, digest, true, true);
        assert_eq!(evidence.push_component(bootloader), Ok(()));
        assert_eq!(evidence.push_component(kernel), Ok(()));
        evidence
    }

    #[test]
    fn complete_evidence_permits_normal_boot() {
        assert_eq!(
            BootProtection::evaluate(&valid_evidence()),
            BootDecision::PermitNormalBoot
        );
    }

    #[test]
    fn missing_a1_evidence_denies() {
        let mut evidence = valid_evidence();
        evidence.a1_verified = false;
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::A1NotVerified)
        );
    }

    #[test]
    fn unauthenticated_boot_configuration_denies() {
        let mut evidence = valid_evidence();
        evidence.boot_configuration_authenticated = false;
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::BootConfigurationUnauthenticated)
        );
    }

    #[test]
    fn stale_rollback_floor_denies() {
        let mut evidence = valid_evidence();
        evidence.rollback_floor_valid = false;
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::RollbackFloorInvalid)
        );
    }

    #[test]
    fn component_digest_mismatch_denies() {
        let mut evidence = valid_evidence();
        evidence.components[1] = Some(ComponentEvidence::new(
            ComponentKind::Kernel,
            [1; DIGEST_SIZE],
            [2; DIGEST_SIZE],
            true,
            true,
        ));
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::ComponentDigestMismatch)
        );
    }

    #[test]
    fn unmeasured_component_denies() {
        let mut evidence = valid_evidence();
        let digest = [0x5A; DIGEST_SIZE];
        evidence.components[1] = Some(ComponentEvidence::new(
            ComponentKind::Kernel,
            digest,
            digest,
            true,
            false,
        ));
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::ComponentNotMeasured)
        );
    }

    #[test]
    fn unauthorized_component_denies() {
        let mut evidence = valid_evidence();
        let digest = [0x5A; DIGEST_SIZE];
        evidence.components[1] = Some(ComponentEvidence::new(
            ComponentKind::Kernel,
            digest,
            digest,
            false,
            true,
        ));
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::ComponentNotAuthorized)
        );
    }

    #[test]
    fn duplicate_component_kind_denies() {
        let mut evidence = valid_evidence();
        let digest = [0x5A; DIGEST_SIZE];
        assert_eq!(
            evidence.push_component(ComponentEvidence::new(
                ComponentKind::Kernel,
                digest,
                digest,
                true,
                true,
            )),
            Ok(())
        );
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::DuplicateComponent)
        );
    }

    #[test]
    fn capacity_is_bounded() {
        let mut evidence = BootEvidence::empty();
        let digest = [0x5A; DIGEST_SIZE];
        for _ in 0..MAX_COMPONENTS {
            assert_eq!(
                evidence.push_component(ComponentEvidence::new(
                    ComponentKind::Other,
                    digest,
                    digest,
                    true,
                    true,
                )),
                Ok(())
            );
        }
        assert_eq!(
            evidence.push_component(ComponentEvidence::new(
                ComponentKind::Kernel,
                digest,
                digest,
                true,
                true,
            )),
            Err(FailureReason::ComponentCapacityExceeded)
        );
    }

    #[test]
    fn recovery_requires_explicit_authorization() {
        let mut evidence = valid_evidence();
        evidence.recovery_requested = true;
        evidence.recovery_image_authorized = false;
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::RecoveryNotAuthorized)
        );
    }

    #[test]
    fn authorized_recovery_is_restricted() {
        let mut evidence = valid_evidence();
        evidence.recovery_requested = true;
        evidence.recovery_image_authorized = true;
        let digest = [0x33; DIGEST_SIZE];
        evidence.components = [None; MAX_COMPONENTS];
        evidence.component_count = 0;
        assert_eq!(
            evidence.push_component(ComponentEvidence::new(
                ComponentKind::RecoveryImage,
                digest,
                digest,
                true,
                true,
            )),
            Ok(())
        );
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::PermitRestrictedRecovery
        );
    }

    #[test]
    fn recovery_never_implicitly_falls_back() {
        let mut evidence = valid_evidence();
        evidence.a1_verified = false;
        evidence.recovery_requested = false;
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::A1NotVerified)
        );
    }

    #[test]
    fn missing_component_record_denies() {
        let mut evidence = valid_evidence();
        evidence.components[1] = None;
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::ComponentMissing)
        );
    }

    #[test]
    fn empty_digest_is_not_accepted() {
        let mut evidence = valid_evidence();
        evidence.components[1] = Some(ComponentEvidence::new(
            ComponentKind::Kernel,
            [0; DIGEST_SIZE],
            [0; DIGEST_SIZE],
            true,
            true,
        ));
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::ComponentDigestMismatch)
        );
    }
    fn facts() -> ChainFacts {
        ChainFacts {
            a4_active: true,
            session_verified: true,
            chain_intact: true,
            verified_for_image: true,
            measured_for_image: true,
            contradicted: false,
        }
    }

    #[test]
    fn complete_chain_facts_are_accepted() {
        assert_eq!(judge_chain(&facts()), Ok(()));
    }

    #[test]
    fn every_missing_chain_fact_is_refused_with_its_own_reason() {
        let cases: [(fn(&mut ChainFacts), FailureReason); 6] = [
            (|f| f.a4_active = false, FailureReason::A4NotActive),
            (|f| f.session_verified = false, FailureReason::A1NotVerified),
            (|f| f.chain_intact = false, FailureReason::A1NotVerified),
            (|f| f.contradicted = true, FailureReason::A1NotVerified),
            (
                |f| f.verified_for_image = false,
                FailureReason::A3NotAuthorized,
            ),
            (
                |f| f.measured_for_image = false,
                FailureReason::A3NotAuthorized,
            ),
        ];
        for (mutate, expected) in cases {
            let mut current = facts();
            mutate(&mut current);
            assert_eq!(judge_chain(&current), Err(expected));
        }
    }

    #[test]
    fn inactive_a4_wins_over_every_other_failure() {
        let mut current = facts();
        current.a4_active = false;
        current.session_verified = false;
        current.verified_for_image = false;
        assert_eq!(judge_chain(&current), Err(FailureReason::A4NotActive));
    }

    #[test]
    fn a_fresh_evidence_snapshot_carries_no_trust() {
        let evidence = BootEvidence::empty();
        assert!(!evidence.a1_verified() && !evidence.a3_authorized() && !evidence.a4_active());
        assert_eq!(
            BootProtection::evaluate(&evidence),
            BootDecision::Deny(FailureReason::A1NotVerified)
        );
    }

    #[test]
    fn a_dormant_a4_coordinator_yields_a_refusing_fact() {
        let early_boot = EarlyBoot::new();
        assert_ne!(early_boot.state(), InitState::Active);
        let mut current = facts();
        current.a4_active = early_boot.state() == InitState::Active;
        assert_eq!(judge_chain(&current), Err(FailureReason::A4NotActive));
    }
}
