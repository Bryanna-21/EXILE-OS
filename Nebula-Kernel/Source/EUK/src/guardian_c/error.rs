use crate::guardian_b::DenialReason;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    DomainMismatch,
    NotRegistered,
    RegistryFull,
    Duplicate,
    Denied(DenialReason),
    ContextMismatch,
    StalePolicy,
    Locked,
}
pub type Result<T> = core::result::Result<T, Error>;
