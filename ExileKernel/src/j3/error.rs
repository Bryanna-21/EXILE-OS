
use crate::irq;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum J3Error {
    InvalidRegistryTag,
    InvalidCapacity,
    Capacity,
    QueueFull,
    InvalidOwner,
    InvalidVector,
    InvalidSequence,
    InvalidDeadline,
    TimeoutTooLong,
    ClockRegression,
    DuplicateIdentity,
    ForeignHandle,
    StaleHandle,
    WrongOwner,
    BindingUnavailable,
    BindingMismatch,
    VectorNotBound,
    InvalidState,
    Expired,
    RecoveryRequired,
    AccountingInvariant,
    QueueInvariant,
    DispatchRejected,
    Irq(irq::IrqError),
}
pub type Result<T> = core::result::Result<T, J3Error>;
