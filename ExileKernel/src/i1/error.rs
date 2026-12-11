//! Data-free error type shared by every I1 module.
use crate::g2::bar::BarError;
use crate::g2::resource::ResourceError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum I1Error {
    // Range / descriptor validation.
    ZeroLength,
    Overflow,
    OutOfRange,
    InvalidPortRange,
    BadAlignment,
    Misaligned,
    BadSize,
    KindMismatch,
    InvalidDevice,
    InvalidHolder,
    // BAR decoding.
    InvalidBarIndex,
    MissingUpperDword,
    UnexpectedUpperDword,
    ReservedBarType,
    EmptyMask,
    NonPowerOfTwoSize,
    MisalignedBase,
    BarTypeMismatch,
    BarSlotConflict,
    BarOverlap,
    G1Mismatch,
    // Reservation.
    PolicyDenied,
    TableFull,
    QuotaExceeded,
    Conflict,
    Duplicate,
    RamOverlap,
    DeviceExists,
    DeviceUnknown,
    DeviceInUse,
    // Handles and release.
    StaleHandle,
    ForeignHandle,
    WrongCaller,
    ReleasePending,
    GenerationExhausted,
    MirrorFailure,
    RollbackIncomplete,
    InvalidState,
}

pub type Result<T> = core::result::Result<T, I1Error>;

impl From<ResourceError> for I1Error {
    fn from(e: ResourceError) -> Self {
        match e {
            ResourceError::ZeroLength => Self::ZeroLength,
            ResourceError::Overflow => Self::Overflow,
            ResourceError::AddressOutOfRange => Self::OutOfRange,
            ResourceError::InvalidPortRange => Self::InvalidPortRange,
        }
    }
}

impl From<BarError> for I1Error {
    fn from(e: BarError) -> Self {
        match e {
            BarError::InvalidIndex => Self::InvalidBarIndex,
            BarError::MissingUpperDword => Self::MissingUpperDword,
            BarError::UnexpectedUpperDword => Self::UnexpectedUpperDword,
            BarError::ReservedType => Self::ReservedBarType,
            BarError::EmptyMask => Self::EmptyMask,
            BarError::NonPowerOfTwoSize => Self::NonPowerOfTwoSize,
            BarError::MisalignedBase => Self::MisalignedBase,
            BarError::Overflow => Self::Overflow,
            BarError::TypeMismatch => Self::BarTypeMismatch,
            BarError::Resource(r) => r.into(),
        }
    }
}
