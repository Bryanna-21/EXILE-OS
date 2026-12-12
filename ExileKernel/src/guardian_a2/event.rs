//! Journal event vocabulary and severities.
//! SPDX-License-Identifier: Apache-2.0

use super::types::{Generation, RegionId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum EventKind {
    RegionRegistered = 1,
    Activated = 2,
    BaselineEstablished = 3,
    BaselineStaged = 4,
    BaselineCommitted = 5,
    BaselineUpdateDenied = 6,
    MeasurementMatched = 7,
    MeasurementUnavailable = 8,
    ViolationModification = 9,
    ViolationPermission = 10,
    StateChanged = 11,
    RegionRevoked = 12,
    PolicyChanged = 13,
    PolicyChangeDenied = 14,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

impl EventKind {
    pub const fn severity(self) -> Severity {
        match self {
            EventKind::ViolationModification
            | EventKind::ViolationPermission
            | EventKind::RegionRevoked => Severity::Critical,
            EventKind::MeasurementUnavailable
            | EventKind::BaselineUpdateDenied
            | EventKind::PolicyChanged
            | EventKind::PolicyChangeDenied => Severity::Warning,
            _ => Severity::Info,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub(super) seq: u64,
    pub(super) kind: EventKind,
    pub(super) region: Option<RegionId>,
    pub(super) generation: Generation,
    pub(super) detail: u64,
}

impl Event {
    pub const fn seq(&self) -> u64 {
        self.seq
    }

    pub const fn kind(&self) -> EventKind {
        self.kind
    }

    pub const fn region(&self) -> Option<RegionId> {
        self.region
    }

    pub const fn generation(&self) -> Generation {
        self.generation
    }

    pub const fn detail(&self) -> u64 {
        self.detail
    }

    pub const fn is_critical(&self) -> bool {
        matches!(self.kind.severity(), Severity::Critical)
    }
}
