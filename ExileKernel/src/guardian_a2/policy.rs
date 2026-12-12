//! Deterministic enforcement policy.
//! SPDX-License-Identifier: Apache-2.0
//!
//! The policy decides how loudly a violation is answered (escalation) and how
//! much tolerance non-final states get. It can NEVER change what the trust
//! state machine allows, and it can never make a Compromised region usable.

use super::error::{A2Error, Result};
use super::trust_state::{Reason, RegionTrust};
use super::types::Generation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EnforcementMode {
    /// Violations are recorded and regions still change state, but nothing
    /// escalates and Pending/Degraded regions remain usable (audited).
    AuditOnly = 1,
    /// Violations escalate and only Trusted regions are usable.
    Enforce = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Violation {
    UnauthorizedModification,
    MeasurementUnavailable,
    PermissionDrift,
    WritableExecutableObserved,
}

/// What the monitor must do about a violation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Response {
    pub target: RegionTrust,
    pub reason: Reason,
    pub escalate: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Policy {
    mode: EnforcementMode,
    generation: Generation,
}

impl Policy {
    pub const fn new(mode: EnforcementMode) -> Self {
        Self {
            mode,
            generation: Generation::ZERO,
        }
    }

    pub const fn mode(&self) -> EnforcementMode {
        self.mode
    }

    pub const fn generation(&self) -> Generation {
        self.generation
    }

    /// Pure and deterministic: same (mode, violation) always yields the same
    /// response.
    pub const fn respond(&self, violation: Violation) -> Response {
        let escalate = matches!(self.mode, EnforcementMode::Enforce);
        match violation {
            Violation::UnauthorizedModification => Response {
                target: RegionTrust::Compromised,
                reason: Reason::UnauthorizedModification,
                escalate,
            },
            Violation::PermissionDrift | Violation::WritableExecutableObserved => Response {
                target: RegionTrust::Compromised,
                reason: Reason::PermissionDrift,
                escalate,
            },
            Violation::MeasurementUnavailable => Response {
                target: RegionTrust::Degraded,
                reason: Reason::MeasurementUnavailable,
                escalate: false,
            },
        }
    }

    /// Mode change. Relaxing to AuditOnly is refused while any region is
    /// Compromised: a policy change must not be a way around trust state.
    pub fn set_mode(&mut self, mode: EnforcementMode, any_compromised: bool) -> Result<()> {
        if mode == self.mode {
            return Ok(());
        }
        if mode == EnforcementMode::AuditOnly && any_compromised {
            return Err(A2Error::PolicyChangeDenied);
        }
        self.generation = self.generation.next().ok_or(A2Error::GenerationExhausted)?;
        self.mode = mode;
        Ok(())
    }
}
