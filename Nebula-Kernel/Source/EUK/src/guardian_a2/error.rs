//! A2 error type: every failure is explicit, typed and stably numbered.
//! SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum A2Error {
    InvalidRegionId = 1,
    InvalidBoundary = 2,
    BoundaryOverflow = 3,
    Misaligned = 4,
    RegionTooLarge = 5,
    InvalidPermissions = 6,
    WritableExecutable = 7,
    PermissionKindMismatch = 8,
    DuplicateRegion = 9,
    OverlappingRegion = 10,
    RegistryFull = 11,
    RegistrySealed = 12,
    RegionNotFound = 13,
    NotActivated = 14,
    AlreadyActivated = 15,
    IllegalTransition = 16,
    GenerationExhausted = 17,
    RegionCompromised = 18,
    RegionRevoked = 19,
    NoBaseline = 20,
    BaselineExists = 21,
    BaselineStale = 22,
    UpdateNotPermitted = 23,
    UpdateNotPending = 24,
    MeasurementUnavailable = 25,
    MeasurementFailed = 26,
    TrustCeiling = 27,
    PolicyChangeDenied = 28,
    JournalFull = 29,
    JournalSequenceExhausted = 30,
    HandoffA1NotVerified = 31,
    HandoffEvidenceMissing = 32,
    HandoffChainBroken = 33,
    HandoffRestrictedNotAllowed = 34,
    InvariantViolated = 35,
    RegionNotReady = 36,
}

pub type Result<T> = core::result::Result<T, A2Error>;

impl A2Error {
    pub const fn code(self) -> u16 {
        self as u16
    }
}
