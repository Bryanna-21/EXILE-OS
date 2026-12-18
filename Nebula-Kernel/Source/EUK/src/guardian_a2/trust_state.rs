//! Per-region trust states, reasons and the trust record.
//! SPDX-License-Identifier: Apache-2.0

use super::types::Generation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RegionTrust {
    Unregistered = 0,
    Pending = 1,
    Trusted = 2,
    Degraded = 3,
    Compromised = 4,
    Revoked = 5,
}

impl RegionTrust {
    pub const ALL: [RegionTrust; 6] = [
        RegionTrust::Unregistered,
        RegionTrust::Pending,
        RegionTrust::Trusted,
        RegionTrust::Degraded,
        RegionTrust::Compromised,
        RegionTrust::Revoked,
    ];

    pub const fn id(self) -> u8 {
        self as u8
    }
}

/// Why a transition happened. Recorded with every transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Reason {
    Registered = 1,
    BaselineEstablished = 2,
    MeasurementMatched = 3,
    MeasurementUnavailable = 4,
    UnauthorizedModification = 5,
    PermissionDrift = 6,
    OperatorRevoked = 7,
    UpdateCommitted = 8,
    TrustCeiling = 9,
}

impl Reason {
    pub const fn id(self) -> u8 {
        self as u8
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TrustRecord {
    pub(super) state: RegionTrust,
    pub(super) generation: Generation,
    pub(super) reason: Option<Reason>,
}

impl TrustRecord {
    pub const fn new() -> Self {
        Self {
            state: RegionTrust::Unregistered,
            generation: Generation::ZERO,
            reason: None,
        }
    }

    pub const fn state(&self) -> RegionTrust {
        self.state
    }

    pub const fn generation(&self) -> Generation {
        self.generation
    }

    pub const fn reason(&self) -> Option<Reason> {
        self.reason
    }
}
