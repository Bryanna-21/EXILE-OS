use crate::{irq, j1};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum J2Error {
    InvalidRegistryTag,
    Capacity,
    InvalidLease,
    InvalidVector,
    DuplicateVector,
    ForeignHandle,
    StaleHandle,
    WrongLease,
    InvalidState,
    RegistrationFailed(irq::IrqError),
    UnregistrationPending(irq::IrqError),
    RecoveryRequired,
    J1(j1::error::J1Error),
}
pub type Result<T> = core::result::Result<T, J2Error>;
impl From<j1::error::J1Error> for J2Error {
    fn from(v: j1::error::J1Error) -> Self {
        Self::J1(v)
    }
}
