#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    InvalidTransition,
    Locked,
    Capacity,
    StaleVersion,
    InvalidPolicy,
    RecoveryDenied,
    SequenceExhausted,
}
pub type Result<T> = core::result::Result<T, Error>;
