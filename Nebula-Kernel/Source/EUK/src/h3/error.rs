use crate::h2::error::H2Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum H3Error {
    Capacity,
    InvalidId,
    StaleGeneration,
    InvalidTransition,
    NotReclaimable,
    Pinned,
    Referenced,
    Reserved,
    Ownership,
    TransactionConflict,
    QueueFull,
    ArithmeticOverflow,
    RetryLimit,
    AlreadyReclaimed,
    Quarantined,
    H2(H2Error),
    InvariantViolation,
}
impl From<H2Error> for H3Error {
    fn from(value: H2Error) -> Self { Self::H2(value) }
}
